#!/bin/zsh
set -euo pipefail

cd "$(dirname "$0")/.."
: "${SOGUEM_RELEASE_REPO:?업데이트를 받을 레포(owner/name)를 SOGUEM_RELEASE_REPO 로 주십시오}"
: "${SOGUEM_BUILD_NUMBER:?빌드 번호를 SOGUEM_BUILD_NUMBER 로 주십시오}"
: "${SOGUEM_SIGN_IDENTITY:?서명 신원 이름을 SOGUEM_SIGN_IDENTITY 로 주십시오}"

./scripts/package-app.sh --live

APP=dist/soguem.app
OUT=dist/release
TAG="desktop-build-${SOGUEM_BUILD_NUMBER}"
ZIP="soguem-${SOGUEM_BUILD_NUMBER}.zip"

echo "▸ 서명 검사"
codesign --verify --deep --strict "$APP"

echo "▸ 압축 → $OUT/$ZIP"
rm -rf "$OUT"
mkdir -p "$OUT"
ditto -c -k --sequesterRsrc --keepParent "$APP" "$OUT/$ZIP"

echo "▸ 업데이트 명세 → $OUT/soguem-update.json"
MANIFEST_TAG="$TAG" MANIFEST_ASSET="$ZIP" \
MANIFEST_SHA256="$(shasum -a 256 "$OUT/$ZIP" | cut -d' ' -f1)" MANIFEST_SIZE="$(stat -f %z "$OUT/$ZIP")" \
node -e '
const e = process.env;
const stamp = JSON.parse(require("node:fs").readFileSync(process.argv[1], "utf8"));
for (const key of ["build", "commit", "committedAt", "repo"]) if (stamp[key] === undefined) throw new Error(`빌드 정보에 ${key} 가 없습니다`);
console.log(JSON.stringify({ ...stamp, tag: e.MANIFEST_TAG, asset: e.MANIFEST_ASSET, sha256: e.MANIFEST_SHA256, size: Number(e.MANIFEST_SIZE) }, null, 2));
' "$APP/Contents/Resources/build.json" > "$OUT/soguem-update.json"

rm -rf "$APP"
echo "✓ $TAG: $OUT/$ZIP · $OUT/soguem-update.json"
