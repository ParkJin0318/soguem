#!/bin/bash
set -euo pipefail

SUPPORT="${1:-$HOME/Library/Application Support/soguem}"
VENV="$SUPPORT/transcription/venv"
HERE="$(cd "$(dirname "$0")" && pwd)"
MODEL_MARK="$VENV/soguem-whisper-model-1"

need() {
  command -v "$1" >/dev/null 2>&1 && return 0
  command -v brew >/dev/null 2>&1 || {
    echo "$1 이(가) 없고 Homebrew 도 없습니다. https://brew.sh 의 설치 명령을 터미널에서 돌린 뒤 다시 눌러 주십시오." >&2
    exit 1
  }
  echo "▸ $1 설치(Homebrew)"
  brew install "$1"
}

need uv
need ffmpeg

mkdir -p "$SUPPORT/transcription"
if [ ! -x "$VENV/bin/python" ]; then
  echo "▸ python 환경 만들기"
  uv venv "$VENV" --python 3.12
fi
echo "▸ mlx-whisper 설치"
uv pip install --python "$VENV/bin/python" mlx-whisper
echo "▸ 확인"
"$VENV/bin/python" -c "import mlx_whisper"
echo "▸ 전사 모델 받기(약 1.5GB)"
"$VENV/bin/python" "$HERE/whisper_transcribe.py" --prepare
touch "$MODEL_MARK"
echo "전사 환경 준비됨: $VENV"
