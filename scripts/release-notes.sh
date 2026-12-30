#!/bin/sh
# Check that the repository is ready for a release tag, then print its section of the changelog.
#
#   sh scripts/release-notes.sh v0.3.0
set -eu
cd "$(dirname "$0")/.."
tag=${1:?usage: release-notes.sh v<version>}
version=${tag#v}
fail() { echo "$tag: $*" >&2; exit 1; }
[ "$tag" = "v$version" ] || fail "the tag must start with v"
for manifest in rustorm/Cargo.toml rustorm-macros/Cargo.toml; do
    actual=$(sed -n 's/^version = "\(.*\)"\r*$/\1/p' "$manifest")
    [ "$actual" = "$version" ] || fail "$manifest has version $actual"
done
# The heading needs a date: "## 0.3.0 (2027-01-15)". Relative links do not work on a release page.
notes=$(tr -d '\r' <CHANGELOG.md | awk -v version="$version" '
    /^## / { inside = $2 == version && $3 ~ /^\([0-9]+-[0-9]+-[0-9]+\)$/; next }
    inside' | sed "s#](docs/#](https://github.com/abumutolib/rustorm/blob/$tag/docs/#g")
[ -n "$notes" ] || fail "CHANGELOG.md needs a section \"## $version (YYYY-MM-DD)\""
printf '%s\n' "$notes"
