from __future__ import annotations

import argparse
import contextlib
import json
import subprocess
import sys
import tempfile
from pathlib import Path

DEFAULT_MODEL = "mlx-community/whisper-large-v3-turbo"
RETRY_NO_SPEECH_THRESHOLD = 0.95
MINIMUM_CLIP_SECONDS = 0.5


def slice_wav(src: Path, start: float, end: float, dest: Path) -> None:
    subprocess.run(
        ["ffmpeg", "-v", "error", "-y", "-ss", f"{start}", "-to", f"{end}",
         "-i", str(src), "-ac", "1", "-ar", "16000", str(dest)],
        check=True,
    )


def transcribe(audio: Path, model: str, lang: str, prompt: str | None, relaxed: bool) -> list[dict]:
    import mlx_whisper

    kw: dict = dict(path_or_hf_repo=model, language=lang, initial_prompt=prompt, verbose=None)
    if relaxed:
        kw["no_speech_threshold"] = RETRY_NO_SPEECH_THRESHOLD
    with contextlib.redirect_stdout(sys.stderr):
        raw = mlx_whisper.transcribe(str(audio), **kw)["segments"]
    segments = []
    for item in raw:
        text = item["text"].strip()
        if text:
            segments.append({"start": float(item["start"]), "end": float(item["end"]), "text": text})
    return segments


def prepare(model: str) -> None:
    from huggingface_hub import snapshot_download

    print(snapshot_download(repo_id=model), file=sys.stderr)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("audio", type=Path, nargs="?")
    ap.add_argument("--lang", default="ko")
    ap.add_argument("--prompt")
    ap.add_argument("--model", default=DEFAULT_MODEL)
    ap.add_argument("--clips", help="[[시작, 끝], …] — 이 구간만 완화해 다시 전사한다")
    ap.add_argument("--prepare", action="store_true", help="전사하지 않고 모델만 받아 둔다")
    args = ap.parse_args()

    if args.prepare:
        prepare(args.model)
        return
    if args.audio is None:
        ap.error("audio 가 필요하다")

    if args.clips is None:
        result = transcribe(args.audio, args.model, args.lang, args.prompt, relaxed=False)
    else:
        result = []
        with tempfile.TemporaryDirectory() as tmp:
            for index, (start, end) in enumerate(json.loads(args.clips)):
                start = max(0.0, float(start))
                if float(end) - start <= MINIMUM_CLIP_SECONDS:
                    continue
                piece = Path(tmp) / f"clip-{index}.wav"
                try:
                    slice_wav(args.audio, start, float(end), piece)
                    recovered = transcribe(piece, args.model, args.lang, args.prompt, relaxed=True)
                except Exception as error:
                    print(f"clip {index} failed: {error}", file=sys.stderr)
                    continue
                for segment in recovered:
                    result.append({"start": segment["start"] + start, "end": segment["end"] + start,
                                   "text": segment["text"]})
    result.sort(key=lambda segment: segment["start"])
    json.dump(result, sys.stdout, ensure_ascii=False)


if __name__ == "__main__":
    main()
