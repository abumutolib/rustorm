#!/bin/sh
# Every test, doctest and example, against the disposable servers in RUSTORM_TEST_SERVER and
# RUSTORM_TEST_PG_BIN (see docs/testing/README.md). Fails if a test was skipped.
set -eu
cd "$(dirname "$0")/.."
: "${RUSTORM_TEST_SERVER:?not set: the PostgreSQL tests would be skipped}"
: "${RUSTORM_TEST_PG_BIN:?not set: the TLS and restart tests would fail}"
log=$(mktemp)
trap 'rm -f "$log"' EXIT
# `| tee` would hide a failure of cargo from `set -e`.
cargo test --workspace --all-features --locked --no-fail-fast --lib --bins --tests -- --include-ignored >"$log" 2>&1 ||
    { cat "$log"; exit 1; }
grep -E "^test |^test result|Running" "$log"
awk '/^test result:/ { passed += $4; ignored += $8 }
     END { print "passed " passed ", skipped " ignored; exit !(passed > 0 && ignored == 0) }' "$log" ||
    { echo "PostgreSQL tests were skipped" >&2; exit 1; }
cargo test -p rustorm --all-features --locked --doc
if [ -n "${RUSTORM_EXAMPLE_DB:-}" ]; then
    for file in rustorm/examples/*.rs; do
        name=$(basename "$file" .rs)
        echo "--- example $name"
        cargo run -q -p rustorm --all-features --locked --example "$name"
    done
fi
