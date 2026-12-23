#!/bin/bash
# Builds a package that installs without Xcode and Rust.
#   scripts/package.sh <address the package will be downloaded from>
# Upload both files from target/package to that address.
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
address="${1:?The address is missing, for example https://example.com/keyferry}"
out="$repo/target/package"
name="keyferry-macos-$(uname -m).tar.gz"

# Signed without a certificate, so no name of a developer ends up in the package.
export RUSTFLAGS="--remap-path-prefix=$HOME=/build"
KEYFERRY_BUILD_ONLY=1 KEYFERRY_SIGN_IDENTITY=- "$repo/scripts/install.sh"
if grep -rlF "$HOME" "$repo/target/stage"; then
  echo "✗ These files contain the path of your home folder." >&2
  exit 1
fi

rm -rf "$out"
mkdir -p "$out"
COPYFILE_DISABLE=1 tar -czf "$out/$name" -C "$repo/target/stage" .
sum="$(shasum -a 256 "$out/$name" | cut -d ' ' -f 1)"
sed -e "s|@ADDRESS@|${address%/}|" -e "s|@NAME@|$name|" -e "s|@SUM@|$sum|" -e "s|@ARCH@|$(uname -m)|g" \
  "$repo/scripts/get.sh" > "$out/install.sh"
echo "✓ Package: target/package"
echo "  Install with: curl -fsSL ${address%/}/install.sh | bash"
