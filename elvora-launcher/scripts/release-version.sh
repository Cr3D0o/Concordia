#!/bin/sh
# Shared version checks for the release scripts. A version is used both in a repository
# path (dist/releases/$version, which make-release.sh removes) and in a tag, so reject
# path separators, whitespace and dot segments before either script does anything.

# Safe to use as a single path component or tag component: a letter or digit followed by
# letters, digits, '.', '_', '+' or '-', with no leading/trailing dot and no '..'.
is_safe_version_token() {
    case "${1:-}" in
        ""|.*|*.|*..*|*/*) return 1 ;;
        *[!0-9A-Za-z._+-]*) return 1 ;;
    esac
    printf '%s\n' "$1" | grep -Eq '^[0-9A-Za-z][0-9A-Za-z._+-]*$'
}

# A release version starts with at least three numeric components and may carry the
# updater's documented suffixes: 0.2.16-arm, 0.2.16-arm-766-gee1fab911, and
# 0.2.17-arm-nightly.20261025.1. This keeps release tags compatible with Updates.Version
# while still rejecting path traversal and malformed forms.
is_release_version() {
    is_safe_version_token "$1" || return 1
    printf '%s\n' "$1" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z._+-]+)*$'
}
