# /// script
# requires-python = "==3.12.*"
# dependencies = [
#     "mlx-whisper==0.4.3",
# ]
#
# [tool.uv]
# # 하위 의존성까지 판을 묶는다
# constraint-dependencies = [
#     "anyio==4.16.0",
#     "certifi==2026.11.20",
#     "charset-normalizer==3.5.2",
#     "click==8.5.1",
#     "filelock==4.3.0",
#     "fsspec==2026.9.0",
#     "h11==0.16.0",
#     "hf-xet==1.8.0",
#     "httpcore2==2.16.2",
#     "httpx2==2.16.2",
#     "huggingface-hub==2.4.0",
#     "idna==3.20",
#     "jinja2==3.1.6",
#     "llvmlite==0.50.0",
#     "markupsafe==3.0.4",
#     "mlx==0.32.4",
#     "mlx-metal==0.32.4",
#     "mlx-whisper==0.4.3",
#     "more-itertools==11.2.1",
#     "mpmath==1.3.0",
#     "networkx==3.7",
#     "numba==0.68.1",
#     "numpy==2.5.5",
#     "packaging==26.3",
#     "pyyaml==6.0.4",
#     "regex==2026.11.19",
#     "requests==2.34.2",
#     "scipy==1.18.1",
#     "setuptools==84.2.1",
#     "sympy==1.14.0",
#     "tiktoken==0.14.0",
#     "torch==2.15.0",
#     "tqdm==4.70.1",
#     "truststore==0.10.5",
#     "typing-extensions==4.16.0",
#     "urllib3==2.8.0",
# ]
# ///
from __future__ import annotations

import argparse
import json
import subprocess
import sys
import tempfile
from datetime import date
from pathlib import Path

import mlx_whisper

DEFAULT_MODEL = "mlx-community/whisper-large-v3-turbo"


def run(cmd: list[str]) -> subprocess.CompletedProcess:
    return subprocess.run(cmd, capture_output=True, text=True, check=True)


def duration_of(path: Path) -> float:
    out = run(["ffprobe", "-v", "error", "-show_entries", "format=duration",
               "-of", "csv=p=0", str(path)])
    return float(out.stdout.strip())


def slice_wav(src: Path, start: float, end: float, dest: Path) -> None:
    subprocess.run(
        ["ffmpeg", "-v", "error", "-y", "-ss", f"{start}", "-to", f"{end}",
         "-i", str(src), "-ac", "1", "-ar", "16000", str(dest)],
        check=True,
    )


def gaps_of(segments: list[dict], total: float, gap_min: float) -> list[tuple[float, float]]:
    gaps: list[tuple[float, float]] = []
    cursor = 0.0
    for s in segments:
        if s["start"] - cursor >= gap_min:
            gaps.append((cursor, s["start"]))
        cursor = max(cursor, s["end"])
    if total - cursor >= gap_min:
        gaps.append((cursor, total))
    return gaps


def transcribe(audio: Path, model: str, lang: str, prompt: str | None,
               relaxed: bool = False) -> list[dict]:
    kw: dict = dict(path_or_hf_repo=model, language=lang,
                    initial_prompt=prompt, verbose=False)
    if relaxed:
        kw["no_speech_threshold"] = 0.95
    return mlx_whisper.transcribe(str(audio), **kw)["segments"]


def mmss(sec: float) -> str:
    sec = int(sec)
    return f"{sec // 60:02d}:{sec % 60:02d}"


def fold_repeats(lines: list[tuple[float, str]]) -> tuple[list[tuple[float, str]], int]:
    out: list[tuple[float, str]] = []
    folded = 0
    for ts, text in lines:
        if out and out[-1][1].strip() == text.strip():
            folded += 1
            continue
        out.append((ts, text))
    return out, folded


def main() -> None:
    ap = argparse.ArgumentParser(description="mlx-whisper 전사 + 커버리지 검사")
    ap.add_argument("inputs", nargs="*", type=Path)
    ap.add_argument("--name", action="append", default=[],
                    help="출력 파일명 겸 제목. 입력 순서대로. 생략하면 입력 파일 이름")
    ap.add_argument("--out-dir", type=Path)
    ap.add_argument("--by", default="claude-code/opus-5", help="프론트매터 generated.by")
    ap.add_argument("--type", default="transcript", help="프론트매터 type")
    ap.add_argument("--meta", action="append", default=[],
                    help='프론트매터에 더할 줄. "key: value" 꼴, 반복 가능')
    ap.add_argument("--prompt", help="고유명사·전문용어. 결과 차이가 가장 큰 옵션이다")
    ap.add_argument("--prompt-file", type=Path)
    ap.add_argument("--lang", default="ko")
    ap.add_argument("--model", default=DEFAULT_MODEL)
    ap.add_argument("--gap-min", type=float, default=10.0, help="갭으로 볼 최소 초")
    ap.add_argument("--no-second-pass", action="store_true", help="갭 재전사를 끈다")
    ap.add_argument("--json", action="store_true", help="세그먼트 원본을 함께 저장")
    ap.add_argument("--overwrite", action="store_true",
                    help="같은 이름의 출력이 있어도 덮어쓴다. 기본은 전사를 시작하기 전에 멈춘다")
    ap.add_argument("--prepare", action="store_true", help="전사하지 않고 모델만 받아 둔다")
    args = ap.parse_args()

    if args.prepare:
        from huggingface_hub import snapshot_download

        print(snapshot_download(repo_id=args.model), file=sys.stderr)
        return
    if not args.inputs or args.out_dir is None:
        ap.error("입력 파일과 --out-dir 이 필요하다")

    prompt = args.prompt
    if args.prompt_file:
        prompt = args.prompt_file.read_text(encoding="utf-8").strip()

    names = [args.name[i] if i < len(args.name) else src.stem for i, src in enumerate(args.inputs)]
    if not args.overwrite:
        suffixes = ["-전사.md"] + (["-세그먼트.json"] if args.json else [])
        taken = [p for n in names for p in (args.out_dir / f"{n}{s}" for s in suffixes) if p.exists()]
        if taken:
            sys.exit("이미 있는 출력: " + ", ".join(str(p) for p in taken) + "\n"
                     "덮어쓰지 않는다. 다른 --name 을 주거나, 버려도 되는 파일이면 --overwrite 를 붙인다.")

    args.out_dir.mkdir(parents=True, exist_ok=True)

    for i, src in enumerate(args.inputs):
        name = names[i]
        total = duration_of(src)
        print(f"{name}: 전사 시작 ({mmss(total)})", flush=True)

        segs = transcribe(src, args.model, args.lang, prompt)
        segs.sort(key=lambda s: s["start"])

        gaps = gaps_of(segs, total, args.gap_min)
        refilled = 0
        if gaps and not args.no_second_pass:
            print(f"{name}: 갭 {len(gaps)}곳 — 재전사", flush=True)
            with tempfile.TemporaryDirectory() as td:
                for gi, (a, b) in enumerate(gaps):
                    piece = Path(td) / f"gap{gi}.wav"
                    slice_wav(src, a, b, piece)
                    for s in transcribe(piece, args.model, args.lang, prompt, relaxed=True):
                        segs.append({"start": s["start"] + a, "end": s["end"] + a,
                                     "text": s["text"]})
                        refilled += 1
            segs.sort(key=lambda s: s["start"])

        missing = sum(b - a for a, b in gaps_of(segs, total, args.gap_min))

        lines = [(s["start"], s["text"].strip()) for s in segs if s["text"].strip()]
        lines, folded = fold_repeats(lines)

        fm = [
            "---",
            f"type: {args.type}",
            f"title: {name}",
            f"source: {src.name}",
            f"duration_seconds: {int(total)}",
            f"transcript_missing_seconds: {int(missing)}",
            f"model: {args.model}",
            f"generated: {{ by: {args.by}, at: {date.today().isoformat()} }}",
            *args.meta,
            "---",
        ]

        head = ["", f"# {name}", "",
                f"> 길이 {mmss(total)} · 미전사 {int(missing)}초 · 모델 `{args.model}`"]
        if folded:
            head.append(f"> Note: 연속으로 같은 문장이 반복된 {folded}줄을 한 줄로 접었다 "
                        "— 무음 구간에서 나타나는 whisper 환각이다.")
        if gaps and not args.no_second_pass:
            head.append(f"> Note: 첫 전사가 {len(gaps)}곳을 통째로 비웠고 그 구간만 잘라 "
                        f"다시 물어 {refilled}개 세그먼트를 채웠다.")
        elif gaps:
            head.append(f"> Note: 갭 {len(gaps)}곳을 재전사하지 않았다(--no-second-pass).")
        head += ["> 기계 전사본이라 인명·용어 오인식이 남아 있다. 인용할 때 원본으로 확인한다.", ""]

        body = [f"[{mmss(ts)}] {text}" for ts, text in lines]
        dest = args.out_dir / f"{name}-전사.md"
        dest.write_text("\n".join(fm + head + body) + "\n", encoding="utf-8")

        if args.json:
            (args.out_dir / f"{name}-세그먼트.json").write_text(
                json.dumps(segs, ensure_ascii=False, indent=1), encoding="utf-8")

        print(f"{name}-전사.md: 길이 {mmss(total)} · 미전사 {int(missing)}초 · "
              f"갭 {len(gaps)}곳 · 반복 접음 {folded}줄 · 줄 {len(lines)}", flush=True)


if __name__ == "__main__":
    main()
