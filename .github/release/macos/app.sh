#!/usr/bin/env bash
# Put a packaged macOS release folder on a disk image as VERA20K.app, for the
# Release workflow (.github/workflows/release.yml):
#   app.sh <package folder> <output .dmg>
# Environment: VERSION (x.y.z), STAMP (the build time, YYYYMMDD-HHMMSS) and
# MACOSX_DEPLOYMENT_TARGET (the oldest macOS the program was built for).
#
# The app keeps its files in ~/Library/Application Support/VERA20k and finds or
# asks for the Yuri's Revenge folder on its first launch (src/app/app_bundle.rs).
# This build stage seals the app with an ad-hoc signature. A separate, protected
# Release job applies Developer ID signing and notarization before publishing.
# The image window shows only VERA20K, a branded Retina backdrop pointing to
# Applications, and Applications (dmg_background.swift, dmg_settings.py);
# README.txt, the licenses, maps, terrain, copilots and languages are in the app's Resources.
set -euo pipefail
package="$1"
dmg="$2"
here="$(cd "$(dirname "$0")" && pwd)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
app="$stage/VERA20K.app"

mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
# The build number, the build time as YYYYMMDD.HHMMSS, tells two builds of one
# version apart in About VERA20K.
sed -e "s/@VERSION@/$VERSION/g" -e "s/@BUILD@/${STAMP/-/.}/g" \
  -e "s/@MINIMUM_MACOS@/$MACOSX_DEPLOYMENT_TARGET/g" \
  "$here/Info.plist.in" > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist" "$here/zh-Hans.lproj/InfoPlist.strings"
# Named like the app, so its menu reads "Quit VERA20K".
cp "$package/vera20k" "$app/Contents/MacOS/VERA20K"
cp "$package/README.txt" "$package/LICENSE-GPL" "$package/THIRD_PARTY_LICENSES.html" \
  "$app/Contents/Resources/"
cp -R "$package/Maps" "$package/Terrain" "$package/Copilots" "$package/languages" "$here/zh-Hans.lproj" "$app/Contents/Resources/"
# The icon at every size macOS uses: Red Alert 2's red star on a tile that fills
# macOS's icon grid (icon_tile.swift).
swift "$here/icon_tile.swift" "$here/../icon.png" "$stage/icon.png"
iconset="$stage/VERA20K.iconset"
mkdir "$iconset"
for size in 16 32 128 256 512; do
  sips -s format png -z "$size" "$size" "$stage/icon.png" \
    --out "$iconset/icon_${size}x${size}.png" > /dev/null
  sips -s format png -z $((size * 2)) $((size * 2)) "$stage/icon.png" \
    --out "$iconset/icon_${size}x${size}@2x.png" > /dev/null
done
iconutil -c icns -o "$app/Contents/Resources/VERA20K.icns" "$iconset"
swift "$here/dmg_background.swift" "$here/../logo.png" "$here/kirov.png" \
  "$stage/dmg-background.png" "$stage/dmg-background@2x.png"
codesign --force --sign - "$app"
codesign --verify --strict --verbose=2 "$app"

python3 -m venv "$stage/venv"
"$stage/venv/bin/pip" install --quiet --disable-pip-version-check --require-hashes \
  -r "$here/requirements.txt"
# hdiutil, which dmgbuild runs, now and then fails on hosted runners with
# "Resource busy".
for attempt in 1 2 3; do
  rm -f "$dmg"
  if "$stage/venv/bin/dmgbuild" -s "$here/dmg_settings.py" \
    -D app="$app" -D background="$stage/dmg-background.png" \
    -D icon="$app/Contents/Resources/VERA20K.icns" VERA20K "$dmg"; then
    exit 0
  fi
  sleep $((attempt * 5))
done
echo "dmgbuild could not create $dmg" >&2
exit 1
