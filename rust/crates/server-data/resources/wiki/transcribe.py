# /// script
# requires-python = "==3.12.*"
# dependencies = []
# ///
from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import tempfile
from datetime import date
from pathlib import Path

MODEL = "TelegramMessenger/TinyASR"
HELPER = os.environ.get("SOGUEM_TRANSCRIBER", "")
SUPPORT = os.environ.get("SOGUEM_TRANSCRIPTION_SUPPORT", "")
MODELS = Path(os.environ.get("SOGUEM_TRANSCRIPTION_MODELS", ""))
SETUP = os.environ.get("SOGUEM_TRANSCRIPTION_SETUP", "")


def run(cmd: list[str]) -> subprocess.CompletedProcess:
    return subprocess.run(cmd, capture_output=True, text=True, check=True)


def duration_of(path: Path) -> float:
    out = run(["ffprobe", "-v", "error", "-show_entries", "format=duration",
               "-of", "csv=p=0", str(path)])
    return float(out.stdout.strip())


def to_wav(src: Path, dest: Path) -> None:
    subprocess.run(
        ["ffmpeg", "-v", "error", "-y", "-i", str(src), "-vn", "-ac", "1", "-ar", "16000", str(dest)],
        check=True,
    )


def prepare(lang: str) -> None:
    if (MODELS / f"{lang}.tzf").exists() and (MODELS / "silero_vad.onnx").exists():
        return
    done = subprocess.run(["/bin/bash", SETUP, SUPPORT, lang], stdout=sys.stderr)
    if done.returncode != 0:
        sys.exit(f"{lang} 전사 모델을 갖추지 못했다")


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


def transcribe(wav: Path, lang: str, prompt: str | None,
               clips: list[tuple[float, float]] | None = None) -> list[dict]:
    command = [HELPER, "transcribe", str(wav), "--models", str(MODELS), "--lang", lang]
    if prompt:
        command += ["--hint", prompt]
    if clips:
        command += ["--clips", ",".join(f"{start}:{end}" for start, end in clips)]
    done = subprocess.run(command, stdout=subprocess.PIPE, text=True)
    if done.returncode != 0:
        sys.exit(f"전사가 멈췄다 (exit {done.returncode})")
    return [json.loads(line) for line in done.stdout.splitlines()]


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
    ap = argparse.ArgumentParser(description="TinyASR 전사 + 커버리지 검사")
    ap.add_argument("inputs", nargs="*", type=Path)
    ap.add_argument("--name", action="append", default=[],
                    help="출력 파일명 겸 제목. 입력 순서대로. 생략하면 입력 파일 이름")
    ap.add_argument("--out-dir", type=Path)
    ap.add_argument("--by", default="claude-code/opus-5", help="프론트매터 generated.by")
    ap.add_argument("--type", default="transcript", help="프론트매터 type")
    ap.add_argument("--meta", action="append", default=[],
                    help='프론트매터에 더할 줄. "key: value" 꼴, 반복 가능')
    ap.add_argument("--prompt", help="고유명사·전문용어를 쉼표로 나열한다")
    ap.add_argument("--prompt-file", type=Path)
    ap.add_argument("--lang", default="ko")
    ap.add_argument("--gap-min", type=float, default=10.0, help="갭으로 볼 최소 초")
    ap.add_argument("--no-second-pass", action="store_true", help="갭 재전사를 끈다")
    ap.add_argument("--json", action="store_true", help="세그먼트 원본을 함께 저장")
    ap.add_argument("--overwrite", action="store_true",
                    help="같은 이름의 출력이 있어도 덮어쓴다. 기본은 전사를 시작하기 전에 멈춘다")
    ap.add_argument("--prepare", action="store_true", help="전사하지 않고 모델만 받아 둔다")
    args = ap.parse_args()

    if args.prepare:
        prepare(args.lang)
        return
    if not args.inputs or args.out_dir is None:
        ap.error("입력 파일과 --out-dir 이 필요하다")
    if not HELPER:
        sys.exit("전사 도구(meeting-audio)가 없다. 앱을 다시 설치한다")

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

    prepare(args.lang)
    args.out_dir.mkdir(parents=True, exist_ok=True)

    for i, src in enumerate(args.inputs):
        name = names[i]
        total = duration_of(src)
        print(f"{name}: 전사 시작 ({mmss(total)})", flush=True)

        with tempfile.TemporaryDirectory() as td:
            wav = Path(td) / "audio.wav"
            to_wav(src, wav)
            segs = transcribe(wav, args.lang, prompt)

            gaps = gaps_of(segs, total, args.gap_min)
            refilled = 0
            if gaps and not args.no_second_pass:
                print(f"{name}: 갭 {len(gaps)}곳 — 재전사", flush=True)
                again = transcribe(wav, args.lang, prompt, gaps)
                refilled = len(again)
                segs = sorted(segs + again, key=lambda s: s["start"])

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
            f"model: {MODEL}",
            f"generated: {{ by: {args.by}, at: {date.today().isoformat()} }}",
            *args.meta,
            "---",
        ]

        head = ["", f"# {name}", "",
                f"> 길이 {mmss(total)} · 미전사 {int(missing)}초 · 모델 `{MODEL}`"]
        if folded:
            head.append(f"> Note: 연속으로 같은 문장이 반복된 {folded}줄을 한 줄로 접었다.")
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
