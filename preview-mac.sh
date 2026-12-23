#!/usr/bin/env bash
# Opens Cleanify on a Mac, with a made-up PC inside it, to look at the interface without Windows.
#
#   ./preview-mac.sh          build and open
#   ./preview-mac.sh --sharp  in the full resolution of a Retina display, at half the speed
#
# It is the development build in sample mode: every scan, clean and removal is pretended, no real file is touched.
# Wine draws much slower than Windows does, so this shows how things look and work, not how smoothly they run.
#
# Needs cargo-xwin and Wine (brew install --cask wine@devel). On the first run it downloads DXVK, which lets Wine
# draw with Metal. Everything it makes is in .preview/; delete that folder to undo it. Wine itself is not changed.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
HERE="$ROOT/.preview"
TARGET=x86_64-pc-windows-msvc
DXVK=dxvk-macOS-async-v1.10.3-20230507-repack
DXVK_SUM=acd1520ad105d8ef124a09c8e11a259a5dc8bdc565ad18e0e52693f9807b2477
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"

WINE="${WINE:-}"
for app in "Wine Devel" "Wine Staging" "Wine Stable"; do
  w="/Applications/$app.app/Contents/Resources/wine/bin/wine"
  if [[ -z "$WINE" && -x "$w" ]]; then WINE="$w"; fi
done
[[ -n "$WINE" ]] || { echo "Wine is missing: brew install --cask wine@devel"; exit 1; }

echo "• building"
cd "$ROOT"
cargo xwin build --release --locked --features dev --target "$TARGET" --target-dir target/preview

export WINEPREFIX="$HERE/wine" WINEDEBUG=-all DXVK_LOG_LEVEL=none MVK_CONFIG_LOG_LEVEL=0
# The last three stop Wine from adding menu entries and from offering to download .NET and a browser.
export WINEDLLOVERRIDES="d3d11,d3d10core=n;winemenubuilder.exe,mscoree,mshtml=d"
C="$WINEPREFIX/drive_c/Cleanify"

if [[ ! -f "$HERE/ready" ]]; then
  echo "• setting up (once)"
  mkdir -p "$HERE/dxvk"
  curl -fsSL -o "$HERE/dxvk.tar.gz" "https://github.com/Gcenx/DXVK-macOS/releases/download/v1.10.3-20230507-repack/$DXVK.tar.gz"
  echo "$DXVK_SUM  $HERE/dxvk.tar.gz" | shasum -a 256 -c - >/dev/null || { echo "the DXVK download is not the expected file"; exit 1; }
  tar -xzf "$HERE/dxvk.tar.gz" -C "$HERE/dxvk" --strip-components 1
  "$WINE" wineboot -i >/dev/null 2>&1
  # Wine shows the whole Mac as drive Z: and links to its Documents and Downloads. The preview needs neither.
  rm -f "$WINEPREFIX/dosdevices/z:"
  find "$WINEPREFIX/drive_c/users" -type l -exec sh -c 'rm "$1" && mkdir "$1"' _ {} \;
  mkdir -p "$C"
  cp "$HERE/dxvk/x64/d3d11.dll" "$HERE/dxvk/x64/d3d10core.dll" "$C/"
  touch "$HERE/ready"
fi
cp "target/preview/$TARGET/release/Cleanify.exe" "$C/"

want=normal retina=n dpi=96
if [[ "${1:-}" == "--sharp" ]]; then want=sharp retina=y dpi=192; fi
if [[ "$(cat "$HERE/ready")" != "$want" ]]; then
  "$WINE" reg add 'HKCU\Software\Wine\Mac Driver' /v RetinaMode /d $retina /f >/dev/null 2>&1
  "$WINE" reg add 'HKCU\Control Panel\Desktop' /v LogPixels /t REG_DWORD /d $dpi /f >/dev/null 2>&1
  "$(dirname "$WINE")/wineserver" -k || true # both are read when Wine starts
  echo $want > "$HERE/ready"
fi

echo "• opening; close the window or press Ctrl+Q to end"
cd "$C"
CLEANIFY_SAMPLE=1 exec "$WINE" 'C:\Cleanify\Cleanify.exe' >"$HERE/log.txt" 2>&1
