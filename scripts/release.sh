#!/bin/bash
# Publishes the version in Cargo.toml: signed, sent to Apple for a check, with its part of CHANGELOG.md.
# The app shows exactly these lines to everyone who has an older version.
#   KEYFERRY_TEAM=<Apple developer team> scripts/release.sh
# KEYFERRY_PATIENCE is how many seconds it waits for Apple before it goes on, 900 without it.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
fail() { echo "✗ $*" >&2; exit 1; }
: "${KEYFERRY_TEAM:?The ID of your Apple developer team is missing}"

version="$(sed -nE 's/^version = "(.*)"/\1/p' Cargo.toml | head -n 1)"
notes="$(awk -v head="## $version" '$0 == head { on = 1; next } /^## / { on = 0 } on' CHANGELOG.md)"
[[ "$notes" == *"- "* ]] || fail "CHANGELOG.md says nothing about $version."
git fetch --quiet origin main
[[ -z "$(git diff --name-only origin/main -- src app extension skills scripts assets Cargo.toml Cargo.lock CHANGELOG.md)" ]] || fail "Something here is not on main yet."
repository="$(gh repo view --json nameWithOwner --jq .nameWithOwner)"
! gh release view "v$version" >/dev/null 2>&1 || fail "Version $version is already out."

scripts/package.sh "https://github.com/$repository/releases/download/v$version"
[[ -d target/signing/checked ]] || notes+="

Apple is still checking this version. Until that is done, macOS blocks the first start of a downloaded app. You can allow it under System Settings, Privacy & Security, “Open Anyway”. The install command works without that."
gh release create "v$version" target/package/* --target "$(git rev-parse origin/main)" --title "Keyferry $version" --notes "$notes"
