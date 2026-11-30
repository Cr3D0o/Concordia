#!/bin/sh
# Builds and publishes one update: signs Concordia.app, creates GitHub release v<version> on the
# current commit and uploads Concordia-macOS.zip, SHA256SUMS and SHA256SUMS.sig. The launcher's
# updater picks the release up as soon as it is live.
#
#     scripts/publish-release.sh <version> [--notes <file>] [--allow-dirty]
#
# One-time setup:
#     brew install gh
#     gh auth login
#
# gh keeps its token in the login Keychain, so after that this script needs no browser and no
# copy of the release from hand. It refuses a dirty working tree by default: the tag has to name
# the code the app was built from. --allow-dirty exists for a throwaway test release.
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
usage() {
    echo "usage: scripts/publish-release.sh <version> [--notes <file>] [--allow-dirty]" >&2
    exit 2
}

version="${1:-}"
[ -n "$version" ] || usage
shift
notes=""
allow_dirty=0
while [ $# -gt 0 ]; do
    case "$1" in
        --notes)
            [ $# -ge 2 ] || usage
            notes="$2"
            shift 2
            ;;
        --allow-dirty)
            allow_dirty=1
            shift
            ;;
        *) usage ;;
    esac
done

command -v gh >/dev/null 2>&1 || { echo "GitHub CLI is not installed: brew install gh" >&2; exit 1; }
gh auth status >/dev/null 2>&1 || { echo "GitHub CLI is not signed in: gh auth login" >&2; exit 1; }
cd "$root"

if [ "$allow_dirty" -eq 0 ] && [ -n "$(git status --porcelain)" ]; then
    echo "the working tree has uncommitted changes; commit them first, or pass --allow-dirty" >&2
    exit 1
fi
if git rev-parse -q --verify "refs/tags/v$version" >/dev/null; then
    echo "tag v$version already exists" >&2
    exit 1
fi
if git ls-remote --exit-code --tags origin "refs/tags/v$version" >/dev/null 2>&1; then
    echo "tag v$version already exists on origin" >&2
    exit 1
fi

"$root/scripts/make-release.sh" "$version"

scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
body="$scratch/notes.md"
if [ -n "$notes" ]; then
    cat "$notes" > "$body"
else
    printf 'Concordia %s for Apple silicon, macOS 14 or later.\n' "$version" > "$body"
fi
cat >> "$body" <<'EOF'

If macOS says it cannot verify Concordia, right-click Concordia.app in Finder and choose Open, then Open again.

Unlocking games needs an engine toolkit; choose one in Settings → Engine.
EOF

out="$root/dist/releases/$version"
gh release create "v$version" \
    "$out/Concordia-macOS.zip" "$out/SHA256SUMS" "$out/SHA256SUMS.sig" \
    --title "Concordia $version" --notes-file "$body" --latest --target "$(git rev-parse HEAD)"

echo
echo "published:"
gh release view "v$version" --json tagName,url,assets --jq '"\(.tagName)  \(.url)", (.assets[] | "  \(.name)  \(.size) bytes")'
