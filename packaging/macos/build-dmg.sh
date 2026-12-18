#!/bin/bash
set -euo pipefail

if [ "$#" -ne 3 ]; then
  echo "Usage: $0 <exécutable> <version> <fichier.dmg>" >&2
  exit 1
fi

binary="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
version="$2"
output="$(cd "$(dirname "$3")" && pwd)/$(basename "$3")"
root="$(cd "$(dirname "$0")/../.." && pwd)"

if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "Version invalide : $version" >&2
  exit 1
fi
if [ ! -f "$binary" ] || [ -e "$output" ]; then
  echo "Exécutable introuvable ou fichier de destination déjà existant." >&2
  exit 1
fi

work="$(mktemp -d "${TMPDIR:-/tmp}/dofunities-dmg.XXXXXX")"
trap 'rm -rf "$work"' EXIT
app="$work/payload/Dofunities.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$work/icon.iconset"
cp "$binary" "$app/Contents/MacOS/dofunities"
chmod 755 "$app/Contents/MacOS/dofunities"

for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$root/assets/app-icon.png" --out "$work/icon.iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" "$root/assets/app-icon.png" --out "$work/icon.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$work/icon.iconset" -o "$app/Contents/Resources/AppIcon.icns"

cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleDevelopmentRegion</key><string>fr</string>
  <key>CFBundleExecutable</key><string>dofunities</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundleIdentifier</key><string>fr.dofunities.window-switcher</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>Dofunities</string>
  <key>CFBundleDisplayName</key><string>Dofunities</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
EOF
ln -s /Applications "$work/payload/Applications"
hdiutil create -quiet -volname "Installer Dofunities" -srcfolder "$work/payload" -format UDZO "$output"
