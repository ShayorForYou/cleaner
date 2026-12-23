#!/usr/bin/env bash
# Builds Cleanify for Windows x64 from macOS or Linux and packages it into dist/:
#   Cleanify-x64.exe          the app on its own (portable)
#   Cleanify-Setup-x64.exe    the installer
#   SHA256SUMS.txt
#
# Needs cargo-xwin and makensis (brew install makensis). The version comes from Cargo.toml.
# To sign both, set CLEANIFY_SIGNING_DIR to a folder with codesign.pfx and pfx-password.txt (needs osslsigncode).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
DIST="$ROOT/dist"
TARGET=x86_64-pc-windows-msvc
SIGN_DIR="${CLEANIFY_SIGNING_DIR:-}"

export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"
export LC_ALL=en_US.UTF-8 # makensis rejects a UTF-8 script under the "C" locale
VERSION="$(sed -n 's/^version *= *"\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)"
echo "Cleanify $VERSION"

sign() { # sign <file>
  [[ -n "$SIGN_DIR" ]] || return 0
  osslsigncode sign -pkcs12 "$SIGN_DIR/codesign.pfx" -readpass "$SIGN_DIR/pfx-password.txt" \
    -n "Cleanify" -h sha256 -ts http://timestamp.digicert.com -in "$1" -out "$1.signed" >/dev/null
  mv -f "$1.signed" "$1"
  echo "  signed $(basename "$1")"
}

echo "• building"
cd "$ROOT"
# Panic messages name source files; without this they would name the home folder of whoever builds.
cargo xwin build --release --locked --target "$TARGET" \
  --config "target.$TARGET.rustflags=[\"--remap-path-prefix=$HOME=~\"]"

mkdir -p "$DIST"
echo "• portable exe"
cp "target/$TARGET/release/Cleanify.exe" "$DIST/Cleanify-x64.exe"
sign "$DIST/Cleanify-x64.exe"

echo "• installer"
makensis -V2 -DVERSION="$VERSION" -DICON="$ROOT/assets/app.ico" -DEXE="$DIST/Cleanify-x64.exe" \
  -DOUTFILE="$DIST/Cleanify-Setup-x64.exe" installer/Cleanify.nsi
sign "$DIST/Cleanify-Setup-x64.exe"

cd "$DIST"
shasum -a 256 Cleanify-x64.exe Cleanify-Setup-x64.exe > SHA256SUMS.txt
echo "• done"
ls -lh Cleanify-*.exe
cat SHA256SUMS.txt
