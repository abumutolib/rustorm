#!/bin/sh
# Runs inside the test container, first as root to install the test authority, then as `tester`.
# Arguments choose the steps; the default is all of them.
set -eu
as_tester() { setpriv --reuid tester --regid tester --init-groups env HOME=/home/tester "$@"; }
step() { printf '\n=== %s\n' "$*"; }
[ $# -gt 0 ] || set -- lint package features msrv dependencies integration tls soak

echo "$(uname -srm), $(rustc --version), $(initdb --version 2>/dev/null || "$RUSTORM_TEST_PG_BIN/initdb" --version)"
for wanted in "$@"; do
    step "$wanted"
    case $wanted in
    lint)
        as_tester cargo fmt --all --check
        as_tester cargo clippy --workspace --all-features --all-targets --locked -- -D warnings
        as_tester env RUSTDOCFLAGS="-D warnings" cargo doc -p rustorm --all-features --no-deps --locked
        ;;
    features) as_tester sh scripts/test-features.sh ;;
    msrv)
        as_tester sh -c 'rm -rf /tmp/msrv && cargo new -q --lib /tmp/msrv && cd /tmp/msrv &&
            export CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS=fallback CARGO_TARGET_DIR=/cache/msrv-target &&
            sed -i "s/^edition.*/edition = \"2021\"\nrust-version = \"1.85\"/" Cargo.toml &&
            cargo add -q rustorm --path /workspace/rustorm --features async,tls-rustls,tracing,json,decimal,chrono &&
            cargo +1.85.0 check'
        ;;
    package)
        as_tester cargo package -p rustorm -p rustorm-macros --locked --allow-dirty
        ;;
    dependencies) as_tester cargo deny --all-features check ;;
    integration) as_tester sh scripts/test-integration.sh ;;
    tls)
        # The same test before and after the operating system learns about the authority.
        tls() { as_tester env RUSTORM_TEST_TLS_TRUSTED="$1" cargo test -p rustorm --all-features --locked --test tls_system_roots; }
        tls no
        cp /certificates/authority.crt /usr/local/share/ca-certificates/rustorm-test.crt
        update-ca-certificates
        tls yes
        ;;
    soak) as_tester cargo test -p rustorm --release --all-features --locked --test soak -- --nocapture ;;
    *) echo "unknown step: $wanted" >&2; exit 2 ;;
    esac
done
step "all steps passed: $*"
