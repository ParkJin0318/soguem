#!/bin/zsh
set -euo pipefail

HERE="${0:A:h}"
cd "$(git -C "$HERE" rev-parse --show-toplevel)"
: "${SOGUEM_RELEASE_REPO:?업데이트를 받을 레포(owner/name)를 SOGUEM_RELEASE_REPO 로 주십시오}"
: "${SOGUEM_BUILD_NUMBER:?빌드 번호를 SOGUEM_BUILD_NUMBER 로 주십시오}"
: "${SOGUEM_SIGN_IDENTITY:?서명 신원 이름을 SOGUEM_SIGN_IDENTITY 로 주십시오}"

"$HERE/package-app.sh" --live

DIST="${SOGUEM_DIST:-dist}"
APP="$DIST/soguem.app"
OUT="$DIST/release"
TAG="desktop-build-${SOGUEM_BUILD_NUMBER}"
ZIP="soguem-${SOGUEM_BUILD_NUMBER}.zip"

echo "▸ 고지 검사"
[[ -s "$APP/Contents/Resources/licenses/README.txt" ]] || { echo "번들에 라이선스 고지가 없습니다: $APP/Contents/Resources/licenses" >&2; exit 1; }

echo "▸ 서명 검사"
codesign --verify --deep --strict "$APP" "$APP"/Contents/Resources/bin/*

echo "▸ 압축 → $OUT/$ZIP"
rm -rf "$OUT"
mkdir -p "$OUT"
ditto -c -k --sequesterRsrc --keepParent "$APP" "$OUT/$ZIP"

echo "▸ 업데이트 명세 → $OUT/soguem-update.json"
jq --arg tag "$TAG" --arg asset "$ZIP" --arg sha256 "$(shasum -a 256 "$OUT/$ZIP" | cut -d' ' -f1)" --argjson size "$(stat -f %z "$OUT/$ZIP")" '
. as $stamp
| (["build", "commit", "committedAt", "repo"] - keys) as $missing
| if $missing == [] then $stamp + { $tag, $asset, $sha256, $size } else error("빌드 정보에 \($missing | join("·")) 가 없습니다") end
' "$APP/Contents/Resources/build.json" > "$OUT/soguem-update.json"

rm -rf "$APP"
echo "✓ $TAG: $OUT/$ZIP · $OUT/soguem-update.json"
