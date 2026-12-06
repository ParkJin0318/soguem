#!/bin/bash
set -euo pipefail

ROOT="${1:-$HOME/Library/Application Support/soguem/diarization}"
MODELS="$ROOT/models"
mkdir -p "$MODELS"

pick_python() {
  for candidate in python3.12 python3.11 python3.10 python3.13; do
    if command -v "$candidate" >/dev/null 2>&1; then echo "$candidate"; return; fi
  done
  echo python3
}

if [ ! -x "$ROOT/venv/bin/python3" ]; then
  echo "▸ python 환경 만들기"
  if command -v uv >/dev/null 2>&1; then
    uv venv --python 3.12 "$ROOT/venv"
  else
    "$(pick_python)" -m venv "$ROOT/venv"
  fi
fi
echo "▸ 패키지 설치(sherpa-onnx·onnxruntime·scipy)"
PACKAGES=(sherpa-onnx onnxruntime scipy numpy)
if command -v uv >/dev/null 2>&1; then
  uv pip install --quiet --python "$ROOT/venv/bin/python3" "${PACKAGES[@]}"
else
  "$ROOT/venv/bin/python3" -m pip install --quiet --upgrade pip
  "$ROOT/venv/bin/python3" -m pip install --quiet "${PACKAGES[@]}"
fi

RELEASES="https://github.com/k2-fsa/sherpa-onnx/releases/download"
SEG_DIR="$MODELS/sherpa-onnx-pyannote-segmentation-3-0"
EMB="$MODELS/3dspeaker_speech_eres2net_base_sv_zh-cn_3dspeaker_16k.onnx"

if [ ! -f "$SEG_DIR/model.onnx" ]; then
  echo "▸ 분할 모델 내려받기"
  curl -fsSL -o "$MODELS/segmentation.tar.bz2.part" \
    "$RELEASES/speaker-segmentation-models/sherpa-onnx-pyannote-segmentation-3-0.tar.bz2"
  tar xjf "$MODELS/segmentation.tar.bz2.part" -C "$MODELS"
  rm -f "$MODELS/segmentation.tar.bz2.part"
fi
if [ ! -f "$EMB" ]; then
  echo "▸ 화자 임베딩 모델 내려받기"
  curl -fsSL -o "$EMB.part" \
    "$RELEASES/speaker-recongition-models/3dspeaker_speech_eres2net_base_sv_zh-cn_3dspeaker_16k.onnx"
  mv "$EMB.part" "$EMB"
fi

echo "▸ 확인"
"$ROOT/venv/bin/python3" -c "import sherpa_onnx, onnxruntime, scipy, numpy"
[ -f "$SEG_DIR/model.onnx" ] && [ -f "$EMB" ]
touch "$ROOT/venv/soguem-diarization-2"
echo "화자 구분 환경 준비됨: $ROOT"
