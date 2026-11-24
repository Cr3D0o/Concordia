#!/bin/sh
# Builds AnyPS5.app: the SwiftUI launcher, its fonts, texts and phone page, the WebRTC
# frameworks, and the Rust unlock helper. No engine toolkit is required to boot; set
# ANYPS5_TOOLKIT to a toolkit folder to carry one inside the app for unlocking games.
#
#     scripts/bundle.sh [output/AnyPS5.app]
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
configuration="${CONFIGURATION:-release}"
app="${1:-$root/dist/AnyPS5.app}"
version="${ANYPS5_VERSION:-$(git describe --tags --always 2>/dev/null | sed 's/^v//')}"
# A commit hash is not a bundle version; use a numeric fallback until a tag exists.
case "$version" in
    [0-9]*.[0-9]*) ;;
    *) version="0.1.0" ;;
esac

"$root/scripts/build-rust.sh" >/dev/null
swift build -c "$configuration" --product AnyPS5
products="$(swift build -c "$configuration" --show-bin-path | tail -1)"
helper="$root/rust/unlocker/target/release/anyps5-unlocker"
[ -x "$helper" ] || { echo "the Rust unlock helper was not built" >&2; exit 1; }

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$app/Contents/Frameworks"
cp "$products/AnyPS5" "$app/Contents/MacOS/AnyPS5"
cp "$helper" "$app/Contents/Resources/anyps5-unlocker"
chmod +x "$app/Contents/Resources/anyps5-unlocker"

# WebRTC for party voice and LiveKit's renamed WebRTC + Rust helper for the optional media
# server. They sit beside the executable in the build; the app carries them in Frameworks.
for folder in "$products" "$products/PackageFrameworks"; do
    [ -d "$folder" ] || continue
    for framework in "$folder"/*.framework; do
        [ -d "$framework" ] || continue
        ditto "$framework" "$app/Contents/Frameworks/$(basename "$framework")"
    done
done
for name in WebRTC LiveKitWebRTC RustLiveKitUniFFI; do
    [ -d "$app/Contents/Frameworks/$name.framework" ] ||
        { echo "$name.framework was not found in $products" >&2; exit 1; }
done
if ! otool -l "$app/Contents/MacOS/AnyPS5" | grep -q "@executable_path/../Frameworks"; then
    install_name_tool -add_rpath "@executable_path/../Frameworks" "$app/Contents/MacOS/AnyPS5"
fi

cp -R "$root/Fonts" "$app/Contents/Resources/fonts"
cp -R "$root/l10n" "$app/Contents/Resources/l10n"
mkdir -p "$app/Contents/Resources/browser-pad"
cp "$root/BrowserPad/index.html" "$app/Contents/Resources/browser-pad/index.html"

scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
swift "$root/icon.swift" "$scratch/icon.png"
mkdir "$scratch/AppIcon.iconset"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$scratch/icon.png" --out "$scratch/AppIcon.iconset/icon_${size}x${size}.png" >/dev/null
    sips -z "$((size * 2))" "$((size * 2))" "$scratch/icon.png" --out "$scratch/AppIcon.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$scratch/AppIcon.iconset" -o "$app/Contents/Resources/AppIcon.icns"

if [ -n "${ANYPS5_TOOLKIT:-}" ]; then
    [ -x "$ANYPS5_TOOLKIT/relinker" ] || { echo "ANYPS5_TOOLKIT has no relinker: $ANYPS5_TOOLKIT" >&2; exit 1; }
    mkdir -p "$app/Contents/Resources/toolkit"
    ditto "$ANYPS5_TOOLKIT" "$app/Contents/Resources/toolkit"
fi

cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>AnyPS5</string>
    <key>CFBundleDisplayName</key><string>AnyPS5</string>
    <key>CFBundleIdentifier</key><string>org.anyps5.launcher</string>
    <key>CFBundleExecutable</key><string>AnyPS5</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>14.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.games</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
    <key>GCSupportsControllerUserInteraction</key><true/>
    <key>NSMicrophoneUsageDescription</key><string>AnyPS5 sends your voice to your friends in AnyTogether parties and calls while your microphone is on.</string>
    <key>NSAppleEventsUsageDescription</key><string>AnyPS5 asks Spotify and Music what is playing and sends them play, pause, next and previous for the Now playing card in the menu over a game.</string>
    <key>NSLocalNetworkUsageDescription</key><string>AnyPS5 finds your phone on this network so it can be used as a controller.</string>
    <key>NSBonjourServices</key><array><string>_anyps5-remote._tcp</string></array>
    <key>CFBundleURLTypes</key>
    <array>
        <dict>
            <key>CFBundleURLName</key><string>AnyPS5 link</string>
            <key>CFBundleURLSchemes</key><array><string>anyps5</string></array>
        </dict>
    </array>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key><string>Folder</string>
            <key>CFBundleTypeRole</key><string>Viewer</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key><array><string>public.folder</string></array>
        </dict>
    </array>
</dict>
</plist>
EOF

codesign --force --deep --sign - --entitlements "$root/AnyPS5.entitlements" "$app"
echo "$app"
