#!/bin/zsh
set -euo pipefail

HERE="${0:A:h}"
cd "$(git -C "$HERE" rev-parse --show-toplevel)"
ROOT="$PWD"
LIVE="" PART_ARGS=()
for arg in "$@"; do
    case "$arg" in
        --live) LIVE=1 ;;
        --dev) PART_ARGS=(--dev) ;;
        *) echo "쓰는 법: package-app.sh [--live] [--dev]" >&2; exit 2 ;;
    esac
done

SHELL_CRATE="rust/crates/soguem-shell"
APP_NAME="$(jq -r .productName "$SHELL_CRATE/tauri.conf.json")"
[[ -f addons/package.env ]] && source addons/package.env
RELEASE_BUNDLE_ID="$(jq -r .identifier "$SHELL_CRATE/tauri.conf.json")"
BUNDLE_ID="${SOGUEM_BUNDLE_ID:-$RELEASE_BUNDLE_ID}"
VERSION="$(jq -r .version "$SHELL_CRATE/tauri.conf.json")"
MINIMUM_SYSTEM="$(jq -r .bundle.macOS.minimumSystemVersion "$SHELL_CRATE/tauri.conf.json")"
DIST="${SOGUEM_DIST:-dist}/${APP_NAME}.app"
RES="$DIST/Contents/Resources"
PARTS=rust/dist

echo "▸ PostgreSQL 실행본 (build-postgres.sh — 이 맥의 빌드 캐시에 있으면 다시 짓지 않는다)"
POSTGRES_PREFIX="${SOGUEM_POSTGRES:-$("$HERE/build-postgres.sh" | tail -1)}"
[[ -f "$POSTGRES_PREFIX/.complete" ]] || { echo "PostgreSQL 실행본이 없습니다: $POSTGRES_PREFIX" >&2; exit 1; }

if [[ -n "${SOGUEM_PREBUILT:-}" ]]; then
    echo "▸ 화면·실행 파일: $PARTS 에 지어 둔 것을 쓴다 (SOGUEM_PREBUILT)"
else
    "$HERE/build-parts.sh" "${PART_ARGS[@]}" pages programs
fi

echo "▸ 번들 조립"
rm -rf "$DIST"
mkdir -p "$DIST/Contents/MacOS" "$RES/bin" "$RES/server" "$RES/meeting" "$RES/knowledge"
cp "$PARTS/bin/soguem-shell" "$DIST/Contents/MacOS/${APP_NAME}"
cp "$PARTS/bin/soguem" "$RES/bin/soguem"
cp "$PARTS/bin/meeting-audio" "$RES/bin/meeting-audio"
SERVER_APP="$RES/bin/soguem-server.app"
mkdir -p "$SERVER_APP/Contents/MacOS" "$SERVER_APP/Contents/Resources"
cp "$PARTS/bin/soguem-server" "$SERVER_APP/Contents/MacOS/soguem-server"
cp -R "$PARTS/ui" "$RES/ui"
cp -R "$PARTS/pwa" "$RES/pwa"
rsync -a --exclude .DS_Store --exclude tests --exclude __pycache__ rust/crates/feature-meetings/resources "$RES/meeting/"
rsync -a --exclude .DS_Store --exclude __pycache__ rust/crates/server-knowledge/resources "$RES/knowledge/"
rsync -a --exclude .DS_Store server/packs/ "$RES/packs/"
(cd "$RES" && find bin meeting knowledge packs pwa -type f -print0 | LC_ALL=C sort -z | xargs -0 shasum -a 256 | shasum -a 256 | cut -c1-12) > "$RES/server/build-id"
cp -R "$POSTGRES_PREFIX" "$RES/postgres"
LICENSES="${RES:A}/licenses"
(cd rust && cargo xtask notices "$LICENSES" "$POSTGRES_PREFIX")
printf '%s' "$ROOT" > "$RES/repo-root"
STAMP_LOCAL="" STAMP_REPO="${SOGUEM_RELEASE_REPO:-}"
if [[ -z "$STAMP_REPO" ]]; then
    STAMP_LOCAL=1
    if [[ "$BUNDLE_ID" == "$RELEASE_BUNDLE_ID" ]]; then STAMP_REPO="$("$HERE/release-repo.sh" "$ROOT")"; fi
    if [[ -n "$STAMP_REPO" ]]; then
        echo "▸ 업데이트: $STAMP_REPO 의 릴리스를 받는 빌드"
    else
        echo "▸ 업데이트: 받지 않는 빌드 (번들 ID 가 릴리스와 다르거나 release 브랜치를 받아 온 GitHub 원격이 없다)"
    fi
fi
jq -cn --arg version "$VERSION" --arg build "${SOGUEM_BUILD_NUMBER:-}" --arg bundleId "$BUNDLE_ID" --arg repo "$STAMP_REPO" --arg local "$STAMP_LOCAL" \
    --arg commit "$(git rev-parse HEAD 2>/dev/null || true)" \
    --arg committedAt "$(TZ=UTC0 git log -1 --format=%cd --date=format-local:%Y-%m-%dT%H:%M:%SZ 2>/dev/null || true)" '
{ $version }
+ if $build == "" then {} else { build: ($build | tonumber) } end
+ if $commit == "" then {} else { $commit } end
+ if $committedAt == "" then {} else { $committedAt } end
+ { $bundleId }
+ if $repo == "" then {} else { $repo } end
+ if $local == "" then {} else { local: true } end
' > "$RES/build.json"
if [[ -n "$LIVE" ]]; then
    echo "▸ 실데이터 폴더를 쓰는 앱으로 표시 (--live)"
    touch "$RES/live"
fi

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
env "${ACTOOL_ENV[@]}" xcrun actool rust/crates/soguem-shell/resources/Assets.xcassets rust/crates/soguem-shell/resources/AppIcon.icon \
    --compile "$RES" \
    --platform macosx --minimum-deployment-target "$MINIMUM_SYSTEM" \
    --app-icon AppIcon \
    --output-partial-info-plist /dev/null > /dev/null
cp "$RES/AppIcon.icns" "$SERVER_APP/Contents/Resources/AppIcon.icns"

echo "▸ Info.plist"
plist() { /usr/libexec/PlistBuddy -c "Set :$2 $3" "$1" 2>/dev/null || /usr/libexec/PlistBuddy -c "Add :$2 string $3" "$1"; }
PLIST="$DIST/Contents/Info.plist"
cp "$SHELL_CRATE/Info.plist" "$PLIST"
plist "$PLIST" CFBundleDevelopmentRegion en
plist "$PLIST" CFBundleDisplayName "${APP_NAME}"
plist "$PLIST" CFBundleExecutable "${APP_NAME}"
plist "$PLIST" CFBundleIdentifier "${BUNDLE_ID}"
plist "$PLIST" CFBundleInfoDictionaryVersion 6.0
plist "$PLIST" CFBundleName "${APP_NAME}"
plist "$PLIST" CFBundlePackageType APPL
plist "$PLIST" CFBundleShortVersionString "${VERSION}"
plist "$PLIST" CFBundleVersion "${SOGUEM_BUILD_NUMBER:-1}"
plist "$PLIST" LSMinimumSystemVersion "${MINIMUM_SYSTEM}"
plist "$PLIST" NSPrincipalClass NSApplication
/usr/libexec/PlistBuddy -c "Add :NSHighResolutionCapable bool true" -c "Add :CFBundleLocalizations array" "$PLIST"
for locale in en rust/crates/shared-base/src/locales/*(/:t); do /usr/libexec/PlistBuddy -c "Add :CFBundleLocalizations: string $locale" "$PLIST"; done

SERVER_PLIST="$SERVER_APP/Contents/Info.plist"
plutil -create xml1 "$SERVER_PLIST"
plist "$SERVER_PLIST" CFBundleExecutable soguem-server
plist "$SERVER_PLIST" CFBundleIdentifier "${BUNDLE_ID}"
plist "$SERVER_PLIST" CFBundleName "${APP_NAME}"
plist "$SERVER_PLIST" CFBundlePackageType APPL
plist "$SERVER_PLIST" CFBundleIconFile AppIcon
plist "$SERVER_PLIST" CFBundleShortVersionString 0
plist "$SERVER_PLIST" CFBundleVersion 0
plist "$SERVER_PLIST" LSMinimumSystemVersion "${MINIMUM_SYSTEM}"
/usr/libexec/PlistBuddy -c "Add :LSBackgroundOnly bool true" "$SERVER_PLIST"

echo "▸ 코드 서명"
IDENTITY="${SOGUEM_SIGN_IDENTITY:-soguem-dev}"
if [[ "$IDENTITY" != "-" ]] && ! security find-identity -p codesigning | grep -q "\"$IDENTITY\""; then
    [[ -z "${SOGUEM_SIGN_IDENTITY:-}" ]] || { echo "서명 신원 $IDENTITY 이 키체인에 없습니다" >&2; exit 1; }
    echo "  (soguem-dev 인증서 없음 — ad-hoc 서명. 재설치마다 마이크·오디오 캡처 권한을 다시 허용해야 합니다)"
    IDENTITY="-"
fi
codesign --force --sign "$IDENTITY" "$RES/bin/meeting-audio" "$RES/bin/soguem" "$SERVER_APP"
find "$RES/postgres" -type f \( -perm -u+x -o -name '*.dylib' \) -print0 | while IFS= read -r -d '' file; do
    file "$file" | grep -q "Mach-O" || continue
    codesign --force --sign "$IDENTITY" "$file" 2>/dev/null || { echo "서명하지 못했습니다: $file" >&2; exit 1; }
done
codesign --force --sign "$IDENTITY" "$DIST"

echo "✓ 완료: $DIST"
echo "  실행: open $DIST"
echo "  녹음에는 마이크·시스템 오디오 권한이, 통화 감지(회의 창 제목)에는 화면 기록 권한이 필요합니다 —"
echo "  시스템 설정 > 개인정보 보호 및 보안에서 허용해 주십시오."
