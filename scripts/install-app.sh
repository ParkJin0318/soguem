#!/bin/zsh
set -euo pipefail

cd "$(dirname "$0")/.."

if [[ -z "${SOGUEM_SIGN_IDENTITY:-}" && -d /Applications/soguem.app ]]; then
    leaf="$(codesign -d -r- /Applications/soguem.app 2>&1 | sed -n 's/.*certificate leaf = H"\([0-9a-fA-F]*\)".*/\1/p' | head -1 || true)"
    if [[ -n "$leaf" ]]; then
        installed="$(security find-identity -p codesigning | grep -i -m1 "$leaf" | sed -n 's/.*"\(.*\)".*/\1/p' || true)"
        if [[ -n "$installed" ]]; then
            echo "▸ 서명 신원: $installed (설치본과 같은 신원)"
            export SOGUEM_SIGN_IDENTITY="$installed"
        fi
    fi
fi

./scripts/prepare-install.sh

./scripts/package-app.sh --live

echo "▸ /Applications 교체"
rm -rf /Applications/soguem.app
mv dist/soguem.app /Applications/soguem.app

echo "✓ 설치했습니다. /Applications/soguem.app 을 열어 주십시오."
