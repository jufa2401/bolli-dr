#!/opt/homebrew/bin/bash
# Packs the release binary as an ad-hoc signed "Bolli DR.app" and zips it to desktop/dist/Bolli-DR-macos.zip.
#
#   desktop/scripts/bundle.sh [BINARY]
#
# BINARY defaults to desktop/target/release/bolli-desktop (build it first, e.g. with scripts/remote-build.sh).
# The bundle id is org.bolli.dr.desktop, which is also the app's data directory under ~/Library/Application Support.
# The icon is the web app's 130 px Bolli icon, scaled. Signed ad hoc (codesign -s -): a downloaded copy needs
# `xattr -dr com.apple.quarantine "Bolli DR.app"` or right-click > Open the first time.
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
desktop_dir="$(cd "$script_dir/.." && pwd)"
repo_dir="$(cd "$desktop_dir/.." && pwd)"
binary="${1:-$desktop_dir/target/release/bolli-desktop}"
dist="$desktop_dir/dist"
app="$dist/Bolli DR.app"
zip="$dist/Bolli-DR-macos.zip"
icon_src="$repo_dir/apps/bolli-dr/icon-bolli-130.png"

if [[ ! -x "$binary" ]]; then
    echo "bundle: no binary at $binary (build it first)" >&2
    exit 1
fi
if ! file "$binary" | grep -q 'Mach-O 64-bit executable arm64'; then
    echo "bundle: $binary is not a macOS arm64 executable" >&2
    exit 1
fi

version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$desktop_dir/Cargo.toml" | head -n 1)"

rm -rf "$app" "$zip"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/bolli-desktop"

# The icon: every size iconutil wants, from the one picture there is
iconset="$(mktemp -d)/AppIcon.iconset"
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$icon_src" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" "$icon_src" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/AppIcon.icns"
rm -rf "$(dirname "$iconset")"

cat >"$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key>
    <string>org.bolli.dr.desktop</string>
    <key>CFBundleName</key>
    <string>Bolli DR</string>
    <key>CFBundleDisplayName</key>
    <string>Bolli DR</string>
    <key>CFBundleExecutable</key>
    <string>bolli-desktop</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${version}</string>
    <key>CFBundleVersion</key>
    <string>${version}</string>
    <key>CFBundleDevelopmentRegion</key>
    <string>da</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.entertainment</string>
    <key>LSMinimumSystemVersion</key>
    <string>12.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
</dict>
</plist>
EOF
plutil -lint "$app/Contents/Info.plist" >/dev/null

codesign --force --deep --sign - "$app"
codesign --verify --deep --strict "$app"

ditto -c -k --norsrc --keepParent "$app" "$zip"
echo "bundle: $zip ($(du -h "$zip" | cut -f1))"
