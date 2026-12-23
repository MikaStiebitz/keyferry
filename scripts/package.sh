#!/bin/bash
# Builds a package that installs without Xcode and Rust.
#   scripts/package.sh <address the package will be downloaded from>
# Upload both files from target/package to that address.
#
# With KEYFERRY_NOTARY_PROFILE it signs with a Developer ID and has Apple check the app, so it
# opens without a warning. The profile comes from: xcrun notarytool store-credentials
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
address="${1:?The address is missing, for example https://example.com/keyferry}"
out="$repo/target/package"
name="Keyferry.zip"

app="$repo/target/stage/Keyferry.app"
notary="${KEYFERRY_NOTARY_PROFILE:-}"
zip() { rm -f "$2"; ditto -c -k --norsrc --noextattr --keepParent "$1" "$2"; }

# Without a profile it is signed without a certificate, so no name ends up in the package.
identity=-
if [[ -n "$notary" ]]; then
  identity="$(security find-identity -v -p codesigning | sed -nE 's/^ *[0-9]+\) ([0-9A-F]{40}) "Developer ID Application.*/\1/p' | head -n 1)"
  [[ -n "$identity" ]] || { echo "✗ There is no Developer ID Application certificate in the keychain." >&2; exit 1; }
fi
export RUSTFLAGS="--remap-path-prefix=$HOME=/build"
KEYFERRY_BUILD_ONLY=1 KEYFERRY_SIGN_IDENTITY="$identity" "$repo/scripts/install.sh"
if grep -rlF "$HOME" "$repo/target/stage"; then
  echo "✗ These files contain the path of your home folder." >&2
  exit 1
fi

rm -rf "$out"
mkdir -p "$out"
zip "$app" "$out/$name"
if [[ -n "$notary" ]]; then
  echo "Apple is checking the app …"
  xcrun notarytool submit "$out/$name" --keychain-profile "$notary" --wait
  xcrun stapler staple "$app"
  spctl --assess --type execute "$app"
  zip "$app" "$out/$name"
fi
sum="$(shasum -a 256 "$out/$name" | cut -d ' ' -f 1)"
sed -e "s|@ADDRESS@|${address%/}|" -e "s|@NAME@|$name|g" -e "s|@SUM@|$sum|" -e "s|@ARCH@|$(uname -m)|g" \
  "$repo/scripts/get.sh" > "$out/install.sh"
echo "✓ Package: target/package"
echo "  Install with: curl -fsSL ${address%/}/install.sh | bash"
