#!/bin/bash
# Builds, signs and installs Keyferry for the current user.
#   scripts/install.sh                      finds Claude Code and Codex on its own
#   scripts/install.sh --claude | --codex   sets up only this one, --no-agents none
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
stage="$repo/target/stage"
app="$stage/Keyferry.app"
setup="$app/Contents/Resources/Setup"  # Everything the app needs to install itself.
fail() { echo "✗ $*" >&2; exit 1; }

command -v cargo >/dev/null || fail "Rust is missing. Install it with: brew install rust"
command -v swift >/dev/null || fail "Xcode or the Command Line Tools are missing."
[[ -d "/Applications/Google Chrome.app" ]] || fail "Google Chrome is missing in /Applications."

echo "Building Keyferry …"
cargo build --release --quiet --manifest-path "$repo/Cargo.toml" --target-dir "$repo/target"
swift build --configuration release --quiet --package-path "$repo/app"

rm -rf "$stage"
mkdir -p "$app/Contents/MacOS" "$setup"
cp "$repo/target/release/keyferry" "$setup/keyferry"
cp -R "$repo/extension" "$repo/skills" "$setup/"
cp "$repo/app/.build/release/Keyferry" "$app/Contents/MacOS/Keyferry"
strip -S -x "$app/Contents/MacOS/Keyferry"  # Debug entries hold the paths of this Mac.
cp "$repo/app/Info.plist" "$app/Contents/Info.plist"
cp -R "$repo/app/Resources/"* "$app/Contents/Resources/"

identities="$(security find-identity -v -p codesigning)"
find_identity() { sed -nE "s/^ *[0-9]+\) ([0-9A-F]{40}) \"$1.*/\1/p" <<<"$identities" | head -n 1; }
identity="${KEYFERRY_SIGN_IDENTITY:-}"  # "-" signs without a certificate.
[[ -n "$identity" ]] || identity="$(find_identity 'Developer ID Application')"
[[ -n "$identity" ]] || identity="$(find_identity 'Apple Development')"

args=(setup)
if [[ -z "$identity" ]]; then
  echo "! No signing certificate found. The keychain will ask again after every new build." >&2
  identity="-"
  args+=(--allow-adhoc)
fi
# Apple checks only apps with a secure timestamp, and gives none to a signature without a certificate.
stamp=--timestamp
[[ "$identity" != "-" ]] || stamp=--timestamp=none
codesign --force "$stamp" --options runtime --identifier dev.keyferry --sign "$identity" "$setup/keyferry"
codesign --force "$stamp" --options runtime --sign "$identity" "$app"
codesign --verify --strict "$setup/keyferry" "$app"

[[ -z "${KEYFERRY_BUILD_ONLY:-}" ]] || { echo "✓ Built and signed: target/stage"; exit 0; }
exec "$setup/keyferry" "${args[@]}" "$@"
