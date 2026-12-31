import argparse
import sys
import wave
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1] / "rust/crates/feature-meetings/resources"))
import diarize as dz  # noqa: E402

MEETINGS = [
    ("K1-3인", (0, 1, 2), 1), ("K2-4인", (1, 2, 3, 4), 2), ("K3-5인", (0, 1, 2, 3, 4), 3),
    ("K4-3인", (5, 6, 7), 4), ("K5-5인", (5, 6, 7, 8, 9), 5), ("K6-6인", (0, 2, 5, 6, 8, 9), 6),
    ("K7-8인", (0, 1, 3, 4, 5, 7, 8, 9), 7), ("K8-2인", (1, 6), 8),
]
LENGTH = 480.0


def single_speech(audio, session):
    windows = len(audio) // dz.WINDOW
    powerset = np.array(dz.POWERSET, dtype=np.int8)
    regions = []
    for first in range(0, windows, 16):
        batch = np.stack([audio[k * dz.WINDOW:(k + 1) * dz.WINDOW] for k in range(first, min(windows, first + 16))])
        labels = powerset[session.run(None, {"x": batch[:, None, :]})[0].argmax(-1)]
        for offset, chunk in enumerate(labels):
            single = (chunk.sum(-1) == 1).astype(int)
            base = (first + offset) * dz.WINDOW
            for a, b in np.flatnonzero(np.diff(np.concatenate([[0], single, [0]]))).reshape(-1, 2):
                start, end = base + int(a / len(single) * dz.WINDOW), base + int(b / len(single) * dz.WINDOW)
                if end - start >= 0.5 * dz.SAMPLE_RATE:
                    regions.append((start, end))
    return regions


def pool(path: Path, session):
    with wave.open(str(path)) as w:
        audio = np.frombuffer(w.readframes(w.getnframes()), dtype=np.int16).astype(np.float32) / 32768.0
    middle, half = int(0.45 * len(audio)), 150 * dz.SAMPLE_RATE
    pieces = [audio[a:b] for a, b in single_speech(audio, session) if middle - half <= a and b <= middle + half]
    speech = np.concatenate(pieces)
    return speech / max(float(np.sqrt(np.mean(speech ** 2))), 1e-6) * 10 ** (-26 / 20)


def build(out: Path, name: str, talks: list, pools: dict, seed: int):
    rng = np.random.default_rng(seed)
    gains = {t: 10 ** (rng.uniform(-4, 4) / 20) for t in talks}
    weights = np.maximum(rng.dirichlet([0.8] * len(talks)), 0.06)
    weights /= weights.sum()
    cursor = {t: 0 for t in talks}
    mix = np.zeros(int((LENGTH + 60) * dz.SAMPLE_RATE), np.float32)
    turns, now, current = [], 0.0, None
    while now < LENGTH:
        others = [i for i, t in enumerate(talks) if t != current]
        current = talks[rng.choice(others, p=weights[others] / weights[others].sum())]
        seconds = rng.uniform(0.5, 1.8) if rng.random() < 0.25 else float(np.clip(rng.lognormal(np.log(7), 0.7), 1.5, 35))
        speech, size = pools[current], int(seconds * dz.SAMPLE_RATE)
        if cursor[current] + size > len(speech):
            cursor[current] = 0
        piece = speech[cursor[current]:cursor[current] + size] * gains[current]
        cursor[current] += size
        start = int(now * dz.SAMPLE_RATE)
        mix[start:start + len(piece)] += piece
        turns.append((now, len(piece) / dz.SAMPLE_RATE, current))
        now += len(piece) / dz.SAMPLE_RATE
        now += -rng.uniform(0.3, 0.8) if rng.random() < 0.12 else rng.uniform(0.15, 0.9)
        now = max(now, turns[-1][0] + 0.2)
    mix = np.clip(mix[:int((now + 1) * dz.SAMPLE_RATE)] + rng.normal(0, 1e-3, int((now + 1) * dz.SAMPLE_RATE)).astype(np.float32), -1, 1)
    with wave.open(str(out / f"{name}.wav"), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(dz.SAMPLE_RATE)
        w.writeframes((mix * 32767).astype(np.int16).tobytes())
    with open(out / f"{name}.rttm", "w") as f:
        for start, seconds, talk in turns:
            f.write(f"SPEAKER {name} 1 {start:.3f} {seconds:.3f} <NA> <NA> {talk} <NA> <NA>\n")
    print(f"{name}: {len(talks)}명 {round(len(mix) / dz.SAMPLE_RATE)}초")


def main() -> int:
    import onnxruntime
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", type=Path, default=HERE / "results/synth")
    parser.add_argument("talks", nargs="+", type=Path)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    session = onnxruntime.InferenceSession(dz.SEGMENTATION_MODEL, providers=["CPUExecutionProvider"])
    pools = {path.stem: pool(path, session) for path in args.talks}
    names = [path.stem for path in args.talks]
    for name, members, seed in MEETINGS:
        if max(members) < len(names):
            build(args.out, name, [names[i] for i in members], pools, seed)
    return 0


if __name__ == "__main__":
    sys.exit(main())
