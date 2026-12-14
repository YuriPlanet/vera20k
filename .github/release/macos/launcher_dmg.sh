#!/usr/bin/env bash
# Package a built macOS VERA20K Launcher.app onto a Retina-backed disk image
# for .github/workflows/launcher-installers.yml:
#   launcher_dmg.sh <path/to/VERA20K Launcher.app> <output .dmg>
#
# Tauri's built-in DMG bundler skips Finder styling under --ci on headless
# runners, leaving an unstyled window with no .DS_Store or background. This
# packages the Tauri-built .app using the same headless dmgbuild + Retina
# backdrop + custom volume icon pipeline as the game (app.sh, dmg_settings.py,
# dmg_background.swift).
set -euo pipefail
if [ "$#" -ne 2 ]; then
  echo "usage: launcher_dmg.sh <VERA20K Launcher.app> <output .dmg>" >&2
  exit 1
fi
app="${1%/}"
dmg="$2"
here="$(cd "$(dirname "$0")" && pwd)"
plist="$app/Contents/Info.plist"
if [ ! -d "$app" ] || [ ! -f "$plist" ]; then
  echo "launcher_dmg.sh: expected an app bundle at $app" >&2
  exit 1
fi
app_base="$(basename "$app")"
if [[ "$app_base" != *.app ]]; then
  echo "launcher_dmg.sh: '$app_base' does not end with .app" >&2
  exit 1
fi
volume_name="${app_base%.app}"
icon_file="$(plutil -extract CFBundleIconFile raw "$plist")"
case "$icon_file" in
  *.icns) ;;
  *) icon_file="$icon_file.icns" ;;
esac
icon="$app/Contents/Resources/$icon_file"
if [ ! -f "$icon" ]; then
  echo "launcher_dmg.sh: missing app icon at $icon" >&2
  exit 1
fi

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

swift "$here/dmg_background.swift" --theme launcher \
  "$here/../logo.png" "$here/kirov.png" \
  "$stage/dmg-background.png" "$stage/dmg-background@2x.png"

python3 -m venv "$stage/venv"
"$stage/venv/bin/pip" install --quiet --disable-pip-version-check --require-hashes \
  -r "$here/requirements.txt"

mkdir -p "$(dirname "$dmg")"
# hdiutil, which dmgbuild runs, now and then fails on hosted runners with
# "Resource busy".
for attempt in 1 2 3; do
  rm -f "$dmg"
  if "$stage/venv/bin/dmgbuild" -s "$here/dmg_settings.py" \
    -D app="$app" -D background="$stage/dmg-background.png" \
    -D icon="$icon" -D icon_y=206 "$volume_name" "$dmg"; then
    exit 0
  fi
  sleep $((attempt * 5))
done
echo "dmgbuild could not create $dmg" >&2
exit 1
