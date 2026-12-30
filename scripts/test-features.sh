#!/bin/sh
# Lint every supported combination of features, and check what the recommended one depends on.
set -eu
cd "$(dirname "$0")/.."
for features in \
    sync async sync,async \
    sync,time async,time sync,async,time \
    sync,chrono async,chrono sync,async,chrono \
    sync,async,time,chrono \
    sync,tls-rustls async,tls-rustls \
    sync,tracing async,tracing \
    sync,json,decimal \
    async,time,tls-rustls,tracing,json,decimal \
    sync,async,time,chrono,tls-rustls,tracing,json,decimal
do
    echo "--- $features"
    cargo clippy -q -p rustorm --no-default-features --features "$features" --all-targets --locked -- -D warnings
done
# The unmaintained `chrono` may only come with the feature of that name.
tree=$(cargo tree -p rustorm --no-default-features --features async,time,tls-rustls,tracing,json,decimal \
    -e normal --target all --locked --prefix none)
if echo "$tree" | grep -E '^(chrono|postgres) v'; then
    echo "unexpected dependency of the async + time configuration" >&2
    exit 1
fi
if cargo check -q -p rustorm --no-default-features --locked 2>/dev/null; then
    echo "a build without a provider must be refused" >&2
    exit 1
fi
echo "all feature combinations passed"
