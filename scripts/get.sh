#!/bin/bash
# Installs Keyferry from a finished package. scripts/package.sh fills in the @ values.
set -euo pipefail

main() {
  fail() { echo "✗ $*" >&2; exit 1; }
  [[ "$(uname -sm)" == "Darwin @ARCH@" ]] || fail "Dieses Paket ist für Macs mit @ARCH@."
  [[ "$(sw_vers -productVersion | cut -d . -f 1)" -ge 26 ]] || fail "Keyferry braucht macOS 26."
  [[ -d "/Applications/Google Chrome.app" ]] || fail "Google Chrome fehlt in /Applications."

  folder="$(mktemp -d)"
  trap 'rm -rf "$folder"' EXIT
  echo "Lade Keyferry …"
  curl -fsSL "@ADDRESS@/@NAME@" -o "$folder/package.tar.gz"
  echo "@SUM@  $folder/package.tar.gz" | shasum -a 256 -c --quiet - || fail "Das Paket ist beschädigt."
  mkdir "$folder/keyferry"
  tar -xzf "$folder/package.tar.gz" -C "$folder/keyferry"
  "$folder/keyferry/keyferry" setup --from "$folder/keyferry" --allow-adhoc "$@"
}

# Called last, so a download that breaks off runs nothing.
main "$@"
