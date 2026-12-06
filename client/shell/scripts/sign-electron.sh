#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."

APP="$(bun -p 'require("path").resolve(require("electron"), "../../..")')"
[[ "$APP" == *.app && -d "$APP" ]] || { echo "Electron.app 을 찾지 못했습니다: $APP — 레포 루트에서 npm install 을 먼저 실행해 주십시오" >&2; exit 1; }

if /usr/bin/codesign --verify "$APP" 2>/dev/null; then exit 0; fi
echo "▸ 개발 실행의 Electron.app 을 번들째 서명합니다(ad-hoc): $APP" >&2
/usr/bin/codesign --force --deep --sign - "$APP"
/usr/bin/codesign --verify "$APP"
