#!/bin/sh
# Stores a second copy of the release signing key in the login Keychain, so losing the file in
# .release/ does not make every future update unpublishable. The key is passed to Swift by path,
# never on a command line.
#
#     scripts/backup-release-key.sh [key name]
#
# Restore it with:
#     security find-generic-password -s "Elvora release signing key" -a <key name> -w \
#         | base64 -D > .release/release-signing.key
#     chmod 600 .release/release-signing.key
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
key="${ELVORA_RELEASE_KEY:-${CONCORDIA_RELEASE_KEY:-$root/.release/release-signing.key}}"
name="${1:-release-2026-11}"
[ -f "$key" ] || { echo "no release key at $key" >&2; exit 1; }
swift "$root/scripts/release-signing.swift" backup "$name" "$key"
stored="$(security find-generic-password -s "Elvora release signing key" -a "$name" -w)"
expected="$(base64 < "$key" | tr -d '\n')"
[ "$stored" = "$expected" ] || { echo "the Keychain copy does not match $key" >&2; exit 1; }
echo "verified the Keychain copy of $name"
