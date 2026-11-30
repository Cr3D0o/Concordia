#!/bin/sh
# Builds a signed release for the GitHub releases page: Concordia.app at the version given,
# zipped as Concordia-macOS.zip, with SHA256SUMS and SHA256SUMS.sig beside it. The launcher's
# updater needs all three in one GitHub release.
#
#     scripts/make-release.sh <version>       e.g. scripts/make-release.sh 0.1.1
#
# The private key is .release/release-signing.key (or CONCORDIA_RELEASE_KEY); its public half
# is release/release-signing.pub and Sources/ConcordiaCore/ReleaseKeys.swift.
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
version="${1:-}"
if [ -z "$version" ]; then
    echo "usage: scripts/make-release.sh <version>" >&2
    exit 2
fi
case "$version" in
    [0-9]*.[0-9]*) ;;
    *) echo "a release version looks like 0.1.1, not $version" >&2; exit 2 ;;
esac

key="${CONCORDIA_RELEASE_KEY:-$root/.release/release-signing.key}"
pub="$root/release/release-signing.pub"
[ -f "$key" ] || { echo "no release key at $key; run scripts/release-signing.swift generate <name>" >&2; exit 1; }
[ -f "$pub" ] || { echo "no public key at $pub" >&2; exit 1; }
if ! grep -qF "$(sed -n 's/^[[:space:]]*//; s/[[:space:]]*$//; /^ed25519 /p' "$pub")" "$root/Sources/ConcordiaCore/ReleaseKeys.swift"; then
    echo "ReleaseKeys.swift does not carry the key in $pub" >&2
    exit 1
fi

out="$root/dist/releases/$version"
echo "building Concordia $version"
CONCORDIA_VERSION="$version" "$root/scripts/bundle.sh" "$root/dist/Concordia.app" >/dev/null

rm -rf "$out"
mkdir -p "$out"
# The updater unpacks the zip and looks for Concordia.app at its root, not inside a folder.
ditto -c -k --sequesterRsrc --keepParent "$root/dist/Concordia.app" "$out/Concordia-macOS.zip"
(cd "$out" && shasum -a 256 Concordia-macOS.zip > SHA256SUMS)
swift "$root/scripts/release-signing.swift" sign "$out/SHA256SUMS" "$key" > "$out/SHA256SUMS.sig"
swift "$root/scripts/release-signing.swift" verify "$out/SHA256SUMS" "$out/SHA256SUMS.sig" "$pub"

unpacked="$(mktemp -d)"
trap 'rm -rf "$unpacked"' EXIT
ditto -x -k "$out/Concordia-macOS.zip" "$unpacked"
built="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$unpacked/Concordia.app/Contents/Info.plist")"
identifier="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$unpacked/Concordia.app/Contents/Info.plist")"
[ "$built" = "$version" ] || { echo "the zip holds Concordia $built, not $version" >&2; exit 1; }
[ "$identifier" = "org.concordia.launcher" ] || { echo "the zip holds $identifier, not org.concordia.launcher" >&2; exit 1; }

echo
echo "release $version in $out"
ls -lh "$out"
echo
echo "Publish a GitHub release tagged v$version with these three assets:"
echo "  Concordia-macOS.zip  SHA256SUMS  SHA256SUMS.sig"
