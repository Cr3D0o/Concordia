#!/bin/sh
# Builds dist/AnyPS5 Converter.app: the release binary, the relinker in Resources, ad-hoc signed.
# Usage: scripts/bundle.sh [path/to/relinker]
set -e
cd "$(dirname "$0")/.."
relinker="${1:-${ANYPS5_RELINKER:-$HOME/Developer/AnyPS5/build-relinker/core/relinker/relinker}}"
[ -f "$relinker" ] || { echo "relinker not found: $relinker (build it with -DANYPS5_RELINKER_ONLY=ON or pass its path)" >&2; exit 1; }
cargo build --release
app="dist/AnyPS5 Converter.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/anyps5 "$app/Contents/MacOS/anyps5"
cp "$relinker" "$app/Contents/Resources/relinker"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleName</key><string>AnyPS5 Converter</string>
	<key>CFBundleDisplayName</key><string>AnyPS5 Converter</string>
	<key>CFBundleIdentifier</key><string>org.anyps5.converter</string>
	<key>CFBundleExecutable</key><string>anyps5</string>
	<key>CFBundlePackageType</key><string>APPL</string>
	<key>CFBundleShortVersionString</key><string>$version</string>
	<key>CFBundleVersion</key><string>$version</string>
	<key>LSMinimumSystemVersion</key><string>11.0</string>
	<key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
codesign --force --deep -s - "$app"
echo "built $app"
