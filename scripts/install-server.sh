#!/bin/zsh
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$PWD"
VAULT=""
MODELS=0
while (( $# > 0 )); do
    case "$1" in
        --vault) VAULT="${2:?--vault 뒤에 폴더가 필요합니다}"; shift 2 ;;
        --models) MODELS=1; shift ;;
        -h|--help) sed -n '2,7p' "$0"; exit 0 ;;
        *) echo "알 수 없는 인자: $1" >&2; exit 2 ;;
    esac
done

if [[ -d /Applications/soguem.app ]]; then
    echo "이 맥에는 soguem 앱이 있습니다. 서버는 앱이 세웁니다 — 앱을 한 번 열어 주십시오." >&2
    exit 1
fi
command -v bun >/dev/null 2>&1 || { echo "bun 이 필요합니다: https://bun.sh" >&2; exit 1; }
BUN="$(command -v bun)"

echo "▸ 의존 설치(레포 루트 npm install)"
[[ -d node_modules ]] || npm install --no-audit --no-fund > /dev/null

echo "▸ PostgreSQL 짓기(이 맥의 빌드 캐시에 있으면 다시 짓지 않는다 — scripts/build-postgres.sh)"
./scripts/build-postgres.sh > /dev/null

DATA="${SOGUEM_HOME:-$HOME/Library/Application Support/soguem}"
SOGUEM="$DATA/server/bin/soguem"
mkdir -p "$DATA"
echo "▸ 서버 에이전트 세우기 ($DATA)"
SOGUEM_HOME="$DATA" "$BUN" run "$ROOT/server/app/main.ts" service ensure --from-repo "$ROOT"

for _ in {1..100}; do [[ -e "$DATA/cli-endpoint.json" ]] && break; sleep 0.2; done
SOGUEM_CLI_APP_HOME="$DATA" "$SOGUEM" server status

if [[ -n "$VAULT" || "$MODELS" == 1 ]]; then
    args=()
    [[ -n "$VAULT" ]] && args+=(--vault "${VAULT:A}" --module wiki)
    [[ "$MODELS" == 1 ]] && args+=(--models --wait)
    echo "▸ 서버 설정"
    SOGUEM_CLI_APP_HOME="$DATA" "$SOGUEM" server setup "${args[@]}" --confirm
fi

if command -v claude >/dev/null 2>&1; then
    if claude mcp get knowledge > /dev/null 2>&1; then
        echo "▸ 터미널 MCP(knowledge)는 이미 등록되어 있습니다"
    else
        echo "▸ 터미널 MCP 등록 (claude mcp add --scope user knowledge)"
        claude mcp add --scope user knowledge -- "$SOGUEM" knowledge mcp > /dev/null 2>&1 \
            || claude mcp get knowledge > /dev/null 2>&1 \
            || echo "  터미널 MCP 를 등록하지 못했습니다 — claude mcp add --scope user knowledge -- \"$SOGUEM\" knowledge mcp 를 다시 실행해 주십시오." >&2
    fi
fi

echo "▸ 터미널 claude 에 팩 싣기 (soguem packs link)"
SOGUEM_CLI_APP_HOME="$DATA" "$SOGUEM" packs link || echo "  팩 링크를 맞추지 못했습니다 — 나중에 soguem packs link 를 다시 실행해 주십시오." >&2

echo "✓ 서버를 세웠습니다. 상태는 soguem server status, 검색은 soguem knowledge search <주제>"
