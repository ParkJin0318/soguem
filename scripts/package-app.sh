#!/bin/zsh
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$PWD"
APP_NAME="soguem"
[[ -f addons/package.env ]] && source addons/package.env
RELEASE_BUNDLE_ID="dev.jinpark.soguem"
BUNDLE_ID="${SOGUEM_BUNDLE_ID:-$RELEASE_BUNDLE_ID}"
VERSION="$(node -p "require('./client/shell/package.json').version")"
DIST="dist/${APP_NAME}.app"
RES="$DIST/Contents/Resources"
ELECTRON_APP="node_modules/electron/dist/Electron.app"
MEETING_AUDIO="${MEETING_AUDIO_HELPER:-client/native/.build/release/meeting-audio}"
BUN_BIN="$(command -v bun)"

[[ -f node_modules/electron/install.js ]] || { echo "Electron 이 없습니다 — 레포 루트에서 npm install 을 먼저 실행해 주십시오"; exit 1; }
node node_modules/electron/install.js
[[ -d "$ELECTRON_APP" ]] || { echo "Electron 바이너리를 받지 못했습니다 — 레포 루트에서 npx install-electron 을 실행해 주십시오"; exit 1; }

echo "▸ PostgreSQL 실행본 (scripts/build-postgres.sh — 이 맥의 빌드 캐시에 있으면 다시 짓지 않는다)"
POSTGRES_PREFIX="${SOGUEM_POSTGRES:-$(./scripts/build-postgres.sh | tail -1)}"
[[ -f "$POSTGRES_PREFIX/.complete" ]] || { echo "PostgreSQL 실행본이 없습니다: $POSTGRES_PREFIX" >&2; exit 1; }

echo "▸ 화면·shell·코어 빌드"
(cd client/app && bun run build > /dev/null)
(cd client/pwa && bun run build > /dev/null)
(cd client/shell && bun run build > /dev/null)

if [[ -z "${MEETING_AUDIO_HELPER:-}" ]]; then
    echo "▸ 캡처 CLI 빌드 (native)"
    (cd client/native && swift build -c release --product meeting-audio)
fi

echo "▸ 번들 조립"
rm -rf "$DIST"
mkdir -p dist
cp -R "$ELECTRON_APP" "$DIST"
rm -f "$RES/default_app.asar" "$RES/electron.icns"

mkdir -p "$RES/app/dist" "$RES/ui" "$RES/server" "$RES/bin"
cp client/shell/dist/main.cjs client/shell/dist/preload.cjs "$RES/app/dist/"
cat > "$RES/app/package.json" <<JSON
{ "name": "${APP_NAME}", "productName": "${APP_NAME}", "version": "${VERSION}", "main": "dist/main.cjs" }
JSON
cp -R client/app/dist/. "$RES/ui/"
(cd server/app && bun build main.ts --target bun --outfile "$ROOT/$RES/server/main.js" > /dev/null)
mkdir -p "$RES/cli"
(cd tools && bun build src/cli.ts --target bun --outfile "$ROOT/$RES/cli/soguem.js" > /dev/null)
mkdir -p "$RES/meeting"
cp -R server/feature/meetings/resources "$RES/meeting/resources"
mkdir -p "$RES/knowledge"
cp -R server/core/knowledge/resources "$RES/knowledge/resources"
mkdir -p "$RES/learning/resources/pdf"
cp -R node_modules/pdfjs-dist/cmaps node_modules/pdfjs-dist/standard_fonts "$RES/learning/resources/pdf/"
rsync -a --exclude .DS_Store server/packs/ "$RES/packs/"
cp -R client/pwa/dist "$RES/pwa"
(cd "$RES" && find server/main.js cli packs pwa -type f -print0 | LC_ALL=C sort -z | xargs -0 shasum -a 256 | shasum -a 256 | cut -c1-12) > "$RES/server/build-id"
cp "$MEETING_AUDIO" "$RES/bin/meeting-audio"
cp -R "$POSTGRES_PREFIX" "$RES/postgres"
"$BUN_BIN" server/scripts/third-party-notices.ts "$RES/licenses" "$POSTGRES_PREFIX" ${SOGUEM_RELEASE_REPO:+--strict}
printf '%s' "$ROOT" > "$RES/repo-root"
STAMP_LOCAL="" STAMP_REPO="${SOGUEM_RELEASE_REPO:-}"
if [[ -z "$STAMP_REPO" ]]; then
    STAMP_LOCAL=1
    if [[ "$BUNDLE_ID" == "$RELEASE_BUNDLE_ID" ]]; then STAMP_REPO="$(./scripts/release-repo.sh "$ROOT")"; fi
    if [[ -n "$STAMP_REPO" ]]; then
        echo "▸ 업데이트: $STAMP_REPO 의 릴리스를 받는 빌드"
    else
        echo "▸ 업데이트: 받지 않는 빌드 (번들 ID 가 릴리스와 다르거나 release 브랜치를 받아 온 GitHub 원격이 없다)"
    fi
fi
STAMP_VERSION="$VERSION" STAMP_BUILD="${SOGUEM_BUILD_NUMBER:-}" STAMP_REPO="$STAMP_REPO" STAMP_LOCAL="$STAMP_LOCAL" \
STAMP_BUNDLE_ID="$BUNDLE_ID" \
STAMP_COMMIT="$(git rev-parse HEAD 2>/dev/null || true)" \
STAMP_COMMITTED_AT="$(TZ=UTC0 git log -1 --format=%cd --date=format-local:%Y-%m-%dT%H:%M:%SZ 2>/dev/null || true)" \
node -e '
const e = process.env;
const stamp = { version: e.STAMP_VERSION };
if (e.STAMP_BUILD) stamp.build = Number(e.STAMP_BUILD);
if (e.STAMP_COMMIT) stamp.commit = e.STAMP_COMMIT;
if (e.STAMP_COMMITTED_AT) stamp.committedAt = e.STAMP_COMMITTED_AT;
stamp.bundleId = e.STAMP_BUNDLE_ID;
if (e.STAMP_REPO) stamp.repo = e.STAMP_REPO;
if (e.STAMP_LOCAL) stamp.local = true;
console.log(JSON.stringify(stamp));
' > "$RES/build.json"
if [[ "${1:-}" == "--live" ]]; then
    echo "▸ 실데이터 폴더를 쓰는 앱으로 표시 (--live)"
    touch "$RES/live"
fi

echo "▸ 이름 바꾸기 (실행 파일·헬퍼)"
mv "$DIST/Contents/MacOS/Electron" "$DIST/Contents/MacOS/${APP_NAME}"
for suffix in "" " (GPU)" " (Renderer)" " (Plugin)"; do
    old="$DIST/Contents/Frameworks/Electron Helper${suffix}.app"
    new="$DIST/Contents/Frameworks/${APP_NAME} Helper${suffix}.app"
    [[ -d "$old" ]] || continue
    mv "$old" "$new"
    mv "$new/Contents/MacOS/Electron Helper${suffix}" "$new/Contents/MacOS/${APP_NAME} Helper${suffix}"
    /usr/libexec/PlistBuddy \
        -c "Set :CFBundleName ${APP_NAME} Helper${suffix}" \
        -c "Set :CFBundleIdentifier ${BUNDLE_ID}.helper" \
        "$new/Contents/Info.plist"
done

echo "▸ 에셋 컴파일 (AccentColor·AppIcon.icon → Assets.car + AppIcon.icns)"
ACTOOL_ENV=()
if ! xcrun --find actool > /dev/null 2>&1; then
    XCODE_DEVELOPER=""
    for xcode in /Applications/Xcode.app "$(mdfind "kMDItemCFBundleIdentifier == 'com.apple.dt.Xcode'" 2>/dev/null | head -1 || true)"; do
        if [[ -x "$xcode/Contents/Developer/usr/bin/actool" ]]; then XCODE_DEVELOPER="$xcode/Contents/Developer"; break; fi
    done
    [[ -n "$XCODE_DEVELOPER" ]] || { echo "actool 을 찾지 못했습니다 — Xcode 를 설치하거나 DEVELOPER_DIR 로 Xcode 의 개발자 폴더를 주십시오" >&2; exit 1; }
    echo "  (고른 개발자 도구에 actool 이 없어 $XCODE_DEVELOPER 의 것을 씁니다)"
    ACTOOL_ENV=(DEVELOPER_DIR="$XCODE_DEVELOPER")
fi
env "${ACTOOL_ENV[@]}" xcrun actool client/shell/resources/Assets.xcassets client/shell/resources/AppIcon.icon \
    --compile "$RES" \
    --platform macosx --minimum-deployment-target 15.0 \
    --app-icon AppIcon \
    --output-partial-info-plist /dev/null > /dev/null

echo "▸ 서버 앱 (bin/soguem-server.app)"
SERVER_APP="$RES/bin/soguem-server.app"
mkdir -p "$SERVER_APP/Contents/MacOS" "$SERVER_APP/Contents/Resources"
cp "$BUN_BIN" "$SERVER_APP/Contents/MacOS/soguem-server"
cp "$RES/AppIcon.icns" "$SERVER_APP/Contents/Resources/AppIcon.icns"
cat > "$SERVER_APP/Contents/Info.plist" <<INFO
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleExecutable</key>
	<string>soguem-server</string>
	<key>CFBundleIdentifier</key>
	<string>${BUNDLE_ID}</string>
	<key>CFBundleName</key>
	<string>${APP_NAME}</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleIconFile</key>
	<string>AppIcon</string>
	<key>CFBundleShortVersionString</key>
	<string>0</string>
	<key>CFBundleVersion</key>
	<string>0</string>
	<key>LSBackgroundOnly</key>
	<true/>
	<key>LSMinimumSystemVersion</key>
	<string>15.0</string>
</dict>
</plist>
INFO

PLIST="$DIST/Contents/Info.plist"
plist() { /usr/libexec/PlistBuddy -c "Set :$1 $2" "$PLIST" 2>/dev/null || /usr/libexec/PlistBuddy -c "Add :$1 string $2" "$PLIST"; }
plist CFBundleExecutable "${APP_NAME}"
plist CFBundleIdentifier "${BUNDLE_ID}"
plist CFBundleName "${APP_NAME}"
plist CFBundleDisplayName "${APP_NAME}"
plist CFBundleShortVersionString "${VERSION}"
plist CFBundleVersion "${SOGUEM_BUILD_NUMBER:-1}"
plist CFBundleIconFile AppIcon
plist CFBundleIconName AppIcon
plist NSAccentColorName AccentColor
plist LSMinimumSystemVersion 15.0
plist NSMicrophoneUsageDescription "미팅 녹음 시 마이크 음성을 함께 기록합니다. 오디오는 기기 밖으로 나가지 않습니다."
plist NSAudioCaptureUsageDescription "회의 상대의 소리를 함께 녹음하기 위해 시스템 오디오를 캡처합니다. 오디오는 기기 밖으로 나가지 않습니다."

echo "▸ 코드 서명"
IDENTITY_NAME="${SOGUEM_SIGN_IDENTITY:-soguem-dev}"
if security find-identity -p codesigning | grep -q "\"$IDENTITY_NAME\""; then
    IDENTITY="$IDENTITY_NAME"
elif [[ -n "${SOGUEM_SIGN_IDENTITY:-}" ]]; then
    echo "서명 신원 $IDENTITY_NAME 이 키체인에 없습니다" >&2
    exit 1
else
    echo "  (soguem-dev 인증서 없음 — ad-hoc 서명. 재설치마다 마이크·오디오 캡처 권한을 다시 허용해야 합니다)"
    IDENTITY="-"
fi
codesign --force --sign "$IDENTITY" "$RES/bin/meeting-audio" "$SERVER_APP"
find "$RES/postgres" -type f \( -perm -u+x -o -name '*.dylib' \) -print0 | while IFS= read -r -d '' file; do
    file "$file" | grep -q "Mach-O" || continue
    codesign --force --sign "$IDENTITY" "$file" 2>/dev/null || { echo "서명하지 못했습니다: $file" >&2; exit 1; }
done
codesign --force --deep --sign "$IDENTITY" "$DIST"

echo "✓ 완료: $DIST"
echo "  실행: open $DIST"
echo "  녹음에는 마이크·시스템 오디오 권한이, 통화 감지(회의 창 제목)에는 화면 기록 권한이 필요합니다 —"
echo "  시스템 설정 > 개인정보 보호 및 보안에서 허용해 주십시오."
