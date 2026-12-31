#!/bin/zsh
set -euo pipefail

HERE="${0:A:h}"
cd "$(git -C "$HERE" rev-parse --show-toplevel)"
REPO="${1:-$("$HERE"/release-repo.sh)}"
[[ -n "$REPO" ]] || { echo "release 브랜치를 받아 온 GitHub 원격이 없습니다 — git fetch 하거나 레포(owner/name)를 주십시오" >&2; exit 1; }
"$HERE"/prepare-install.sh

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
echo "▸ $REPO 의 최신 릴리스 받기"
gh release download --repo "$REPO" --pattern 'soguem-*.zip' --dir "$TMP"
ditto -x -k "$TMP"/soguem-*.zip "$TMP/unpacked"
APP="$TMP/unpacked/soguem.app"
xattr -dr com.apple.quarantine "$APP" 2>/dev/null || true
echo "▸ 서명 검사"
codesign --verify --deep --strict "$APP"
grep -q '"repo"' "$APP/Contents/Resources/build.json" || { echo "릴리스 빌드가 아닙니다 — 업데이트를 받을 레포가 번들에 없습니다" >&2; exit 1; }

echo "▸ /Applications 교체"
rm -rf /Applications/soguem.app
mv "$APP" /Applications/soguem.app

echo "✓ 설치했습니다. /Applications/soguem.app 을 열어 주십시오."
echo "  처음 열면 마이크·시스템 오디오·화면 기록 권한을 다시 물을 수 있습니다."
