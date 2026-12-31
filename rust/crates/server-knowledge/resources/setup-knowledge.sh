#!/bin/bash
set -euo pipefail

: "${KNOWLEDGE_MODELS:?모델 폴더가 없습니다}"
HERE="$(cd "$(dirname "$0")" && pwd)"
export PATH="/opt/homebrew/bin:/usr/local/bin:$PATH"
mkdir -p "$KNOWLEDGE_MODELS"

fail() { echo "$1" >&2; exit 1; }
sha() { shasum -a 256 "$1" | cut -d' ' -f1; }

if ! command -v llama-server >/dev/null 2>&1; then
  command -v brew >/dev/null 2>&1 || fail "Homebrew 가 없습니다. https://brew.sh 에서 설치한 뒤 다시 눌러 주십시오."
  echo "▸ llama.cpp 설치(Homebrew)"
  brew install llama.cpp >/dev/null || fail "llama.cpp 를 설치하지 못했습니다."
fi

if [[ -z "${EMBED_PRESENT:-}" ]]; then
  echo "▸ 임베딩 모델 받기(약 560MB)"
  part="$KNOWLEDGE_MODELS/$EMBED_FILE.part"
  curl -fL --retry 3 -o "$part" "$EMBED_URL" || fail "임베딩 모델을 받지 못했습니다: $EMBED_URL"
  [[ "$(sha "$part")" == "$EMBED_SHA256" ]] || fail "받은 임베딩 모델의 해시가 다릅니다. $part 를 남겨 둡니다."
  mv "$part" "$KNOWLEDGE_MODELS/$EMBED_FILE"
fi

if [[ -z "${RERANK_PRESENT:-}" ]]; then
  if ! command -v uv >/dev/null 2>&1; then
    command -v brew >/dev/null 2>&1 || fail "uv 가 없습니다. brew install uv 로 설치해 주십시오."
    echo "▸ uv 설치(Homebrew)"
    brew install uv >/dev/null || fail "uv 를 설치하지 못했습니다."
  fi
  echo "▸ 재순위 모델 만들기(변환 도구를 받느라 몇 분 걸립니다)"
  uv run --quiet --script "$HERE/build-reranker.py" "$KNOWLEDGE_MODELS/$RERANK_FILE" \
    || fail "재순위 모델을 만들지 못했습니다."
fi
echo "▸ 끝"
