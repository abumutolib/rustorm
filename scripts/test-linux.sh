#!/bin/sh
# Run the test suite on Linux against disposable PostgreSQL servers. Needs Docker with Compose.
#
#   scripts/test-linux.sh                    all steps
#   scripts/test-linux.sh integration tls    some of: lint package features msrv dependencies integration tls soak
#
# PG_MAJOR (default 16) and RUST_VERSION choose versions; RUSTORM_SOAK=short|extended|long.
# KEEP_CACHE=1 keeps the build cache for the next run. Everything else is always removed.
set -eu
cd "$(dirname "$0")/../docker/testing"
clean() {
    docker compose down --remove-orphans --timeout 5
    docker volume rm -f rustorm-testing_certificates >/dev/null
    [ -n "${KEEP_CACHE:-}" ] || docker volume rm -f rustorm-testing_cache >/dev/null
}
trap clean EXIT
trap 'exit 130' INT TERM
docker compose build certificates
docker compose run --rm tests "$@"
