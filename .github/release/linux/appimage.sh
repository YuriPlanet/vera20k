#!/usr/bin/env bash
# Put a packaged Linux release folder in a single-file AppImage, for the Release
# workflow (.github/workflows/release.yml):
#   appimage.sh <package folder> <output .AppImage>
# Needs desktop-file-validate (desktop-file-utils).
#
# The AppImage keeps its files in ~/.local/share/VERA20k and finds or asks for
# the Yuri's Revenge folder on its first launch (src/app/app_bundle.rs). It holds
# only the program, which uses the system's ALSA, Vulkan and window libraries.
# README.txt and the licenses are in usr/share/doc/vera20k, maps, terrain, copilots and languages
# in usr/share/vera20k.
set -euo pipefail
package="$1"
output="$2"
here="$(cd "$(dirname "$0")" && pwd)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

# appimagetool, and the AppImage runtime it puts in front of the files, pinned
# by checksum; without --runtime-file, appimagetool downloads the newest. Each
# release runner packages its own build, x64 or 64-bit ARM: ELF machines 62
# and 183.
case "$(uname -m)" in
  x86_64)
    arch=x86_64 machine=62
    tool_sha256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
    runtime_sha256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
    ;;
  aarch64)
    arch=aarch64 machine=183
    tool_sha256=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158
    runtime_sha256=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444
    ;;
  *) echo "No AppImage tools for $(uname -m)" >&2; exit 1 ;;
esac
# The runtime starts the program, so the program must be for this machine too.
test "$(od -An -tu2 -j18 -N2 "$package/vera20k" | tr -d ' ')" = "$machine" \
  || { echo "$package/vera20k is not an $arch program" >&2; exit 1; }
fetch() {
  curl -sSfL --retry 3 -o "$2" "$1"
  echo "$3  $2" | sha256sum --check --strict --quiet
}
fetch "https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-$arch.AppImage" \
  "$stage/appimagetool" "$tool_sha256"
fetch "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-$arch" \
  "$stage/runtime" "$runtime_sha256"
chmod +x "$stage/appimagetool"

app="$stage/VERA20K.AppDir"
mkdir -p "$app/usr/bin" "$app/usr/share/doc/vera20k" "$app/usr/share/vera20k"
cp "$package/vera20k" "$app/usr/bin/"
cp "$package/README.txt" "$package/LICENSE-GPL" "$package/THIRD_PARTY_LICENSES.html" \
  "$app/usr/share/doc/vera20k/"
cp -R "$package/Maps" "$package/Terrain" "$package/Copilots" "$package/languages" "$app/usr/share/vera20k/"
ln -s usr/bin/vera20k "$app/AppRun"
cp "$here/vera20k.desktop" "$app/"
# Red Alert 2's red star, as the icon desktops show and as the .DirIcon file
# managers read; appimagetool keeps a .DirIcon that is a file.
cp "$here/../icon.png" "$app/vera20k.png"
cp "$here/../icon.png" "$app/.DirIcon"

# appimagetool is an AppImage itself; extracted, it runs without FUSE.
ARCH="$arch" APPIMAGE_EXTRACT_AND_RUN=1 "$stage/appimagetool" --no-appstream \
  --runtime-file "$stage/runtime" "$app" "$output"
