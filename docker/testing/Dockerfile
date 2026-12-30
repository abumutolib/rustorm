# The Linux test runner: Rust, plus PostgreSQL's server tools, which the TLS and restart tests
# use to start private clusters.
ARG RUST_VERSION=1.98
FROM rust:${RUST_VERSION}-slim-trixie
ARG PG_MAJOR=16
RUN apt-get update \
 && apt-get install -y --no-install-recommends git ca-certificates curl openssl postgresql-common \
 && sed -i 's/#\?create_main_cluster.*/create_main_cluster = false/' /etc/postgresql-common/createcluster.conf \
 && /usr/share/postgresql-common/pgdg/apt.postgresql.org.sh -y \
 && apt-get install -y --no-install-recommends "postgresql-${PG_MAJOR}" \
 && rm -rf /var/lib/apt/lists/*
RUN rustup component add rustfmt clippy \
 && rustup toolchain install 1.85.0 --profile minimal --no-self-update
ARG DENY_VERSION=0.22.3
ARG DENY_SHA256
RUN set -eu; [ "$(uname -m)" = x86_64 ] || exit 0; \
    name="cargo-deny-${DENY_VERSION}-x86_64-unknown-linux-musl"; \
    curl -fsSL -o /tmp/deny.tgz "https://github.com/EmbarkStudios/cargo-deny/releases/download/${DENY_VERSION}/${name}.tar.gz"; \
    echo "${DENY_SHA256}  /tmp/deny.tgz" | sha256sum -c -; \
    tar -xzf /tmp/deny.tgz -C /usr/local/bin --strip-components=1 "${name}/cargo-deny"; rm /tmp/deny.tgz
# initdb refuses to run as root, and tests have no business being root.
RUN useradd --create-home tester && mkdir -p /cache/cargo /cache/target /cache/msrv-target && chown -R tester /cache \
 && chmod -R a+rwX /usr/local/rustup
ENV CARGO_HOME=/cache/cargo CARGO_TARGET_DIR=/cache/target CARGO_TERM_COLOR=never \
    RUSTUP_NO_UPDATE_CHECK=1 PATH=/usr/local/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    RUSTORM_TEST_PG_BIN=/usr/lib/postgresql/${PG_MAJOR}/bin
WORKDIR /workspace
ENTRYPOINT ["/bin/sh", "/workspace/docker/testing/run.sh"]
