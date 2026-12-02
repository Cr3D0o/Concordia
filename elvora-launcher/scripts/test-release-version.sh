#!/bin/sh
# Regression test for scripts/release-version.sh. The release scripts use a version as a
# path component and a tag, so a path-traversal form must never be accepted.
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
. "$root/scripts/release-version.sh"

failures=0

check() {
    function="$1"
    expected="$2"
    value="$3"
    if "$function" "$value"; then
        actual="accept"
    else
        actual="reject"
    fi
    if [ "$actual" != "$expected" ]; then
        printf 'FAIL: %s %s (expected %s, got %s)\n' "$function" "$value" "$expected" "$actual" >&2
        failures=$((failures + 1))
    fi
}

# Bundle-safe and release versions: the updater's documented architecture, git-describe and
# nightly suffixes must remain buildable.
for version in 0.1.13 1.0.0 0.2.16-arm 0.2.16-arm-766-gee1fab911 \
    0.2.17-arm-nightly.20261025.1 0.2.17-arm-nightly.20261025.1-3-gabc1234; do
    check is_safe_version_token accept "$version"
    check is_release_version accept "$version"
done

# A release version still needs three numeric components.
for version in 0.1 0.1.13- 0.1.13/..; do
    check is_release_version reject "$version"
done

# No release script may turn these into a path component.
for version in '' '../0.1.13' '.0.1.13' '0.1.13.' '0.1..13' '0.1.13/..' \
    '0.1.13 x' '0.1.13
extra' '0.1.13$'; do
    check is_safe_version_token reject "$version"
    check is_release_version reject "$version"
done

if [ "$failures" -ne 0 ]; then
    printf '%s release-version check(s) failed\n' "$failures" >&2
    exit 1
fi
printf 'release-version checks passed\n'
