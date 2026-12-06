import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import diarize as dz  # noqa: E402

DIM = 64


def voices(count, seed=0):
    rng = np.random.default_rng(seed)
    return dz.normalized(rng.normal(size=(count, DIM)))


def around(voice, count, spread, rng):
    return voice + rng.normal(scale=spread, size=(count, DIM))


def chunk_pairs(count, first=0):
    return np.array([(first + k, 0) for k in range(count)], dtype=np.int64)


def test_흔들리는_짧은_지문이_많아도_말한_사람_수만큼만_나온다():
    rng = np.random.default_rng(1)
    speakers = voices(3)
    long_ = np.concatenate([around(v, 40, 0.08, rng) for v in speakers])
    short = np.concatenate([around(v, 30, 0.25, rng) for v in speakers])
    embeddings = np.concatenate([long_, short])
    truth = np.concatenate([np.repeat(np.arange(3), 40), np.repeat(np.arange(3), 30)])
    clean = np.concatenate([np.full(len(long_), 5.0), np.full(len(short), 0.5)])
    pairs = chunk_pairs(len(embeddings))

    assignment = dz.cluster(pairs, embeddings, clean)

    assert len(set(assignment.tolist())) == 3
    mapping = {t: a for t, a in zip(truth[:120], assignment[:120])}
    assert len(set(mapping.values())) == 3
    accuracy = np.mean([mapping[t] == a for t, a in zip(truth, assignment)])
    assert accuracy > 0.95


def test_지문이_몇_개뿐인_군집은_화자로_치지_않는다():
    rng = np.random.default_rng(2)
    speakers = voices(3, seed=3)
    main = np.concatenate([around(speakers[0], 40, 0.08, rng), around(speakers[1], 40, 0.08, rng)])
    stray = around(speakers[2], dz.MINOR_CLUSTER - 1, 0.05, rng)
    embeddings = np.concatenate([main, stray])
    clean = np.full(len(embeddings), 4.0)

    assignment = dz.cluster(chunk_pairs(len(embeddings)), embeddings, clean)

    assert len(set(assignment.tolist())) == 2


def test_목소리가_닮은_두_사람도_가른다():
    rng = np.random.default_rng(7)
    base, side = voices(2, seed=8)
    side = dz.normalized(side - (side @ base) * base)
    angle = 2 * np.arcsin(0.65 / 2)
    first, second = base, np.cos(angle) * base + np.sin(angle) * side
    assert abs(np.linalg.norm(first - second) - 0.65) < 1e-6
    embeddings = np.concatenate([around(first, 60, 0.04, rng), around(second, 60, 0.04, rng)])

    assignment = dz.cluster(chunk_pairs(len(embeddings)), embeddings, np.full(len(embeddings), 4.0))

    assert len(set(assignment[:60].tolist())) == 1 and len(set(assignment[60:].tolist())) == 1
    assert assignment[0] != assignment[60]


def test_한_사람만_말하면_한_사람이다():
    rng = np.random.default_rng(9)
    embeddings = around(voices(1, seed=10)[0], 80, 0.08, rng)
    assignment = dz.cluster(chunk_pairs(len(embeddings)), embeddings, np.full(len(embeddings), 4.0))
    assert set(assignment.tolist()) == {0}


def test_한_창의_로컬_화자끼리는_다른_사람이_된다():
    rng = np.random.default_rng(4)
    speakers = voices(2, seed=5)
    embeddings = np.concatenate([around(speakers[0], 30, 0.08, rng), around(speakers[1], 30, 0.08, rng)])
    pairs = chunk_pairs(len(embeddings))
    clean = np.full(len(embeddings), 4.0)
    both = np.stack([speakers[0] * 0.9 + speakers[1] * 0.1, speakers[0] * 0.8 + speakers[1] * 0.2])
    embeddings = np.concatenate([embeddings, both])
    pairs = np.concatenate([pairs, np.array([(999, 0), (999, 1)])])
    clean = np.concatenate([clean, [0.5, 0.5]])

    assignment = dz.cluster(pairs, embeddings, clean)

    assert assignment[-1] != assignment[-2]


def test_군집을_지을_만큼_말한_지문이_없으면_한_사람이다():
    embeddings = voices(4, seed=6)
    assignment = dz.cluster(chunk_pairs(4), embeddings, np.full(4, 0.5))
    assert assignment.tolist() == [0, 0, 0, 0]
    assert dz.cluster(np.zeros((0, 2), dtype=np.int64), np.zeros((0, DIM)), np.zeros(0)).tolist() == []


def frames(seconds):
    return int(round(seconds * dz.SAMPLE_RATE / dz.FRAME_SHIFT))


def test_창들의_표를_모아_시간축의_턴을_짓는다():
    num_frames = 589
    seconds = 14.0
    num_samples = int(seconds * dz.SAMPLE_RATE)
    chunks = dz.chunk_count(num_samples)
    labels = np.zeros((chunks, num_frames, 3), dtype=np.int8)
    pairs, assignment = [], []
    for chunk in range(chunks):
        begin = chunk * dz.STEP / dz.SAMPLE_RATE
        for local, (start, end, speaker) in enumerate([(0.5, 6.0, 0), (7.0, 13.0, 1)]):
            a = max(0, frames(start - begin)); b = min(num_frames, frames(end - begin))
            if b - a <= 0:
                continue
            labels[chunk, a:b, local] = 1
            pairs.append((chunk, local)); assignment.append(speaker)

    turns = dz.reconstruct(labels, np.array(pairs), np.array(assignment), num_samples)

    assert [speaker for _, _, speaker in turns] == [0, 1]
    (s0, e0, _), (s1, e1, _) = turns
    assert abs(s0 - 0.5) < 0.1 and abs(e0 - 6.0) < 0.1
    assert abs(s1 - 7.0) < 0.1 and abs(e1 - 13.0) < 0.1


def test_짧은_틈은_잇고_짧은_턴은_버린다():
    num_frames = 589
    labels = np.zeros((1, num_frames, 3), dtype=np.int8)
    labels[0, frames(1.0):frames(3.0), 0] = 1
    labels[0, frames(3.3):frames(5.0), 0] = 1
    labels[0, frames(7.0):frames(7.1), 1] = 1

    turns = dz.reconstruct(labels, np.array([(0, 0), (0, 1)]), np.array([0, 1]), 10 * dz.SAMPLE_RATE)

    assert len(turns) == 1
    start, end, speaker = turns[0]
    assert speaker == 0 and abs(start - 1.0) < 0.1 and abs(end - 5.0) < 0.1


def test_화자_이름은_처음_말한_차례다():
    out = dz.labeled([(0.0, 1.0, 2), (1.5, 2.0, 0), (3.0, 4.0, 2)])
    assert [turn["speaker"] for turn in out] == ["S1", "S2", "S1"]
    assert out[0] == {"speaker": "S1", "start": 0.0, "end": 1.0}


def test_창_수는_끝을_덮는다():
    assert dz.chunk_count(1) == 1
    assert dz.chunk_count(dz.WINDOW) == 1
    assert dz.chunk_count(dz.WINDOW + 1) == 2
    assert dz.chunk_count(dz.WINDOW + dz.STEP) == 2
    assert dz.chunk_count(dz.WINDOW + dz.STEP + 1) == 3
