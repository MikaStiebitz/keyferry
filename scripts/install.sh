#!/bin/bash
# Builds, signs and installs Keyferry for the current user.
#   scripts/install.sh                      finds Claude Code and Codex on its own
#   scripts/install.sh --claude | --codex   sets up only this one, --no-agents none
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
stage="$repo/target/stage"
app="$stage/Keyferry.app"
fail() { echo "✗ $*" >&2; exit 1; }

command -v cargo >/dev/null || fail "Rust is missing. Install it with: brew install rust"
command -v swift >/dev/null || fail "Xcode or the Command Line Tools are missing."
[[ -d "/Applications/Google Chrome.app" ]] || fail "Google Chrome is missing in /Applications."

echo "Building Keyferry …"
cargo build --release --quiet --manifest-path "$repo/Cargo.toml" --target-dir "$repo/target"
swift build --configuration release --quiet --package-path "$repo/app"

rm -rf "$stage"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$repo/target/release/keyferry" "$stage/keyferry"
cp -R "$repo/extension" "$repo/skills" "$stage/"
cp "$repo/app/.build/release/Keyferry" "$app/Contents/MacOS/Keyferry"
strip -S -x "$app/Contents/MacOS/Keyferry"  # Debug entries hold the paths of this Mac.
cp "$repo/app/Info.plist" "$app/Contents/Info.plist"
cp -R "$repo/app/Resources/"* "$app/Contents/Resources/"

identities="$(security find-identity -v -p codesigning)"
find_identity() { sed -nE "s/^ *[0-9]+\) ([0-9A-F]{40}) \"$1.*/\1/p" <<<"$identities" | head -n 1; }
identity="${KEYFERRY_SIGN_IDENTITY:-}"
[[ -n "$identity" ]] || identity="$(find_identity 'Developer ID Application')"
[[ -n "$identity" ]] || identity="$(find_identity 'Apple Development')"

args=(setup --from "$stage")
if [[ -z "$identity" ]]; then
  echo "! No signing certificate found. The keychain will ask again after every new build." >&2
  identity="-"
  args+=(--allow-adhoc)
fi
codesign --force --options runtime --identifier dev.keyferry --sign "$identity" "$stage/keyferry"
codesign --force --options runtime --sign "$identity" "$app"
codesign --verify --strict "$stage/keyferry" "$app"

[[ -z "${KEYFERRY_BUILD_ONLY:-}" ]] || { echo "✓ Built and signed: target/stage"; exit 0; }
exec "$stage/keyferry" "${args[@]}" "$@"
