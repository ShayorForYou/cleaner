#!/usr/bin/env bash
# Signs Windows programs, on macOS, Linux and Windows: ./sign.sh <file.exe>...
# Without CLEANER_SIGN_TYPE it does nothing. With it, a file that cannot be signed is an error.
#
#   CLEANER_SIGN_TYPE       where the key is, in the words of jsign's --storetype: ESIGNER (SSL.com), CERTUM_SIMPLYSIGN,
#                           TRUSTEDSIGNING (Azure), PKCS12 (a file, for tests), ...
#   CLEANER_SIGN_KEYSTORE   file or address of the key store, for those that need one
#   CLEANER_SIGN_ALIAS      name of the certificate in it
#   CLEANER_SIGN_STOREPASS  password; for SSL.com "user|password"
#   CLEANER_SIGN_KEYPASS    second password; for SSL.com the secret of the one-time codes
#
# For releases they are set on GitHub under Settings > Secrets and variables > Actions: the two passwords as secrets, the
# others as variables. A run started by hand from the Actions tab then signs too, and fails if Windows does not accept it.
# The certificate has to come from an authority that Windows trusts.
#
# https://ebourg.github.io/jsign/ says what each service wants. Needs Java.
set -euo pipefail

[[ -n "${CLEANER_SIGN_TYPE:-}" ]] || exit 0

VERSION=7.7
SHA256=61045bff112a523422fc0a8aa90b45c3606666608ad07b180809adc25dea4db1
TOOLS="$(cd "$(dirname "$0")" && pwd)/target/tools"
JAR="$TOOLS/jsign-$VERSION.jar"

sum() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1 | tr -d '\\'; }

if [[ ! -f "$JAR" ]]; then
  mkdir -p "$TOOLS"
  curl -fsSL --retry 3 -o "$JAR.new" "https://github.com/ebourg/jsign/releases/download/$VERSION/jsign-$VERSION.jar"
  mv -f "$JAR.new" "$JAR"
fi
# It is handed the password, so it has to be exactly the file that was looked at.
[[ "$(sum "$JAR")" == "$SHA256" ]] || { echo "sign.sh: $JAR is not the expected file" >&2; exit 1; }

args=(--storetype "$CLEANER_SIGN_TYPE")
[[ -z "${CLEANER_SIGN_KEYSTORE:-}" ]] || args+=(--keystore "$CLEANER_SIGN_KEYSTORE")
[[ -z "${CLEANER_SIGN_ALIAS:-}" ]] || args+=(--alias "$CLEANER_SIGN_ALIAS")
# By name, so that the passwords do not show in the list of processes.
[[ -z "${CLEANER_SIGN_STOREPASS:-}" ]] || args+=(--storepass env:CLEANER_SIGN_STOREPASS)
[[ -z "${CLEANER_SIGN_KEYPASS:-}" ]] || args+=(--keypass env:CLEANER_SIGN_KEYPASS)

# With the time from a timestamp server the signature stays good after the certificate has run out.
# Git Bash would otherwise take the addresses for paths.
MSYS2_ARG_CONV_EXCL=http java -jar "$JAR" "${args[@]}" --alg SHA-256 --name Cleaner --replace \
  --tsmode RFC3161 --tsaurl http://timestamp.digicert.com,http://ts.ssl.com,http://timestamp.sectigo.com "$@"
