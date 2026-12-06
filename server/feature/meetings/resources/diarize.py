#!/usr/bin/env python3
import json
import os
import subprocess
import sys
import tempfile
import wave

BASE = os.environ.get("MEETING_DIARIZATION_ROOT") or os.path.expanduser(
    "~/Library/Application Support/soguem/diarization")
VENV_PYTHON = os.path.join(BASE, "venv/bin/python3")
SEGMENTATION_MODEL = os.path.join(
    BASE, "models/sherpa-onnx-pyannote-segmentation-3-0/model.onnx")
EMBEDDING_MODEL = os.path.join(
    BASE, "models/3dspeaker_speech_eres2net_base_sv_zh-cn_3dspeaker_16k.onnx")

SAMPLE_RATE = 16000
WINDOW = 160000
FRAME_SHIFT = 270
FRAME_SIZE = 991
STEP = 1 * SAMPLE_RATE
SEGMENT_BATCH = 8
MIN_ACTIVE_FRAMES = 10
MIN_CLEAN_FRAMES = 24
MIN_CLEAN_SECONDS = 2.0
NEIGHBOR_SHARE = 0.03
MIN_NEIGHBORS = 6
MAX_SPEAKERS = 20
MAX_CLUSTERED = 8000
MINOR_CLUSTER = 4
MERGE_COSINE = 0.8
MIN_DURATION_ON = 0.3
MIN_DURATION_OFF = 0.5

POWERSET = (
    (0, 0, 0), (1, 0, 0), (0, 1, 0), (0, 0, 1), (1, 1, 0), (1, 0, 1), (0, 1, 1))


def reexec_in_venv() -> None:
    if (os.path.exists(VENV_PYTHON)
            and os.path.realpath(sys.executable) != os.path.realpath(VENV_PYTHON)):
        os.execv(VENV_PYTHON, [VENV_PYTHON, os.path.abspath(__file__)] + sys.argv[1:])


def read_mono_16k(audio_path: str):
    import numpy as np
    with tempfile.TemporaryDirectory() as tmp:
        wav_path = os.path.join(tmp, "audio.wav")
        subprocess.run(
            ["afconvert", "-f", "WAVE", "-d", "LEI16@16000", "-c", "1",
             audio_path, wav_path],
            check=True, capture_output=True)
        with wave.open(wav_path, "rb") as w:
            frames = w.readframes(w.getnframes())
    audio = np.frombuffer(frames, dtype=np.int16).astype(np.float32)
    del frames
    audio /= 32768.0
    return audio


def chunk_count(num_samples: int) -> int:
    if num_samples <= WINDOW:
        return 1
    return -(-(num_samples - WINDOW) // STEP) + 1


def segment(audio, session):
    import numpy as np
    count = chunk_count(len(audio))
    name = session.get_inputs()[0].name
    powerset = np.array(POWERSET, dtype=np.int8)

    def window(k):
        piece = audio[k * STEP:k * STEP + WINDOW]
        return piece if len(piece) == WINDOW else np.pad(piece, (0, WINDOW - len(piece)))

    labels = []
    for first in range(0, count, SEGMENT_BATCH):
        batch = np.stack([window(k) for k in range(first, min(count, first + SEGMENT_BATCH))])
        logits = session.run(None, {name: batch[:, None, :].astype(np.float32)})[0]
        labels.append(powerset[logits.argmax(-1)])
    return np.concatenate(labels)


def speaker_embeddings(audio, labels, extractor):
    import numpy as np
    num_chunks, num_frames, num_local = labels.shape
    single = labels.sum(-1) == 1
    pairs, embeddings, clean_seconds = [], [], []
    for chunk in range(num_chunks):
        offset = chunk * STEP
        for local in range(num_local):
            active = labels[chunk, :, local] == 1
            if active.sum() < MIN_ACTIVE_FRAMES:
                continue
            clean = active & single[chunk]
            mask = clean if clean.sum() >= MIN_CLEAN_FRAMES else active
            frames = np.flatnonzero(mask)
            runs = np.split(frames, np.flatnonzero(np.diff(frames) > 1) + 1)
            pieces = []
            for run in runs:
                start = offset + int(run[0] / num_frames * WINDOW)
                end = min(len(audio), offset + int((run[-1] + 1) / num_frames * WINDOW))
                if end > start:
                    pieces.append(audio[start:end])
            if not pieces:
                continue
            stream = extractor.create_stream()
            stream.accept_waveform(SAMPLE_RATE, np.concatenate(pieces))
            stream.input_finished()
            if not extractor.is_ready(stream):
                continue
            embeddings.append(np.array(extractor.compute(stream), dtype=np.float64))
            pairs.append((chunk, local))
            clean_seconds.append(clean.sum() / num_frames * WINDOW / SAMPLE_RATE)
    dim = extractor.dim
    return (np.array(pairs, dtype=np.int64).reshape(-1, 2),
            np.array(embeddings, dtype=np.float64).reshape(-1, dim),
            np.array(clean_seconds, dtype=np.float64))


def normalized(x):
    import numpy as np
    return x / np.maximum(np.linalg.norm(x, axis=-1, keepdims=True), 1e-12)


def spectral(vectors, share=NEIGHBOR_SHARE, max_speakers=MAX_SPEAKERS):
    import warnings
    import numpy as np
    from scipy.cluster.vq import kmeans2
    from scipy.linalg import eigh

    count = len(vectors)
    keep = min(count, max(MIN_NEIGHBORS, int(np.ceil(share * count))))
    points32 = vectors.astype(np.float32)
    graph = np.zeros((count, count), dtype=np.float32)
    for first in range(0, count, 1024):
        block = points32[first:first + 1024] @ points32.T
        if keep < count:
            nearest = np.argpartition(-block, keep - 1, axis=1)[:, :keep]
            rows = np.arange(len(block))[:, None]
            graph[first + rows, nearest] = block[rows, nearest]
        else:
            graph[first:first + len(block)] = block
    graph += graph.T
    graph *= 0.5
    np.fill_diagonal(graph, 0)
    degrees = graph.sum(1)
    laplacian = np.negative(graph, out=graph)
    laplacian[np.diag_indices(count)] = degrees
    values, eigenvectors = eigh(laplacian, subset_by_index=[0, min(count, max_speakers + 1) - 1],
                                overwrite_a=True, check_finite=False)
    speakers = int(np.argmax(np.diff(values))) + 1 if len(values) > 1 else 1
    if speakers == 1:
        return np.zeros(count, dtype=np.int64)
    points = eigenvectors[:, :speakers]
    best, best_inertia = None, np.inf
    with warnings.catch_warnings():
        warnings.simplefilter("ignore")
        for seed in range(8):
            centers, labels = kmeans2(points, speakers, iter=30, minit="++", seed=seed)
            inertia = float(((points - centers[labels]) ** 2).sum())
            if inertia < best_inertia:
                best, best_inertia = labels, inertia
    return best.astype(np.int64)


def absorb_minor(vectors, labels, minor=MINOR_CLUSTER):
    import numpy as np
    clusters, sizes = np.unique(labels, return_counts=True)
    major = clusters[sizes > minor]
    if len(major) == 0 or len(major) == len(clusters):
        return labels
    centroids = normalized(np.stack([vectors[labels == k].mean(0) for k in major]))
    out = labels.copy()
    for index in np.flatnonzero(~np.isin(labels, major)):
        out[index] = major[int(np.argmax(centroids @ vectors[index]))]
    return out


def merge_close(vectors, labels, cosine=MERGE_COSINE):
    import numpy as np
    out = labels.copy()
    while True:
        clusters = np.unique(out)
        if len(clusters) < 2:
            break
        centroids = normalized(np.stack([vectors[out == k].mean(0) for k in clusters]))
        similarity = centroids @ centroids.T
        np.fill_diagonal(similarity, -1)
        first, second = np.unravel_index(int(np.argmax(similarity)), similarity.shape)
        if similarity[first, second] < cosine:
            break
        out[out == clusters[second]] = clusters[first]
    return np.unique(out, return_inverse=True)[1]


def cluster(pairs, embeddings, clean_seconds, share=NEIGHBOR_SHARE, merge_cosine=MERGE_COSINE,
            min_clean_seconds=MIN_CLEAN_SECONDS):
    import numpy as np
    from scipy.optimize import linear_sum_assignment

    count = len(embeddings)
    if count == 0:
        return np.zeros(0, dtype=np.int64)
    vectors = normalized(embeddings)
    train = np.flatnonzero(clean_seconds >= min_clean_seconds)
    if len(train) > MAX_CLUSTERED:
        train = train[np.linspace(0, len(train) - 1, MAX_CLUSTERED).astype(np.int64)]
    if len(train) < 2:
        return np.zeros(count, dtype=np.int64)
    labels = merge_close(vectors[train], absorb_minor(vectors[train], spectral(vectors[train], share)), merge_cosine)
    speakers = int(labels.max()) + 1
    centroids = normalized(np.stack([vectors[train][labels == k].mean(0) for k in range(speakers)]))
    scores = vectors @ centroids.T
    assignment = scores.argmax(1)
    for chunk in np.unique(pairs[:, 0]):
        rows = np.flatnonzero(pairs[:, 0] == chunk)
        if len(rows) < 2 or len(rows) > speakers:
            continue
        picked, columns = linear_sum_assignment(-scores[rows])
        assignment[rows[picked]] = columns
    return assignment


def reconstruct(labels, pairs, assignment, num_samples):
    import numpy as np
    num_chunks, num_frames, _ = labels.shape
    speakers = int(assignment.max()) + 1 if len(assignment) else 0
    if speakers == 0:
        return []
    total = int(((num_chunks - 1) * STEP + WINDOW) / FRAME_SHIFT) + 1
    votes = np.zeros((total, speakers))
    active = np.zeros(total)
    covered = np.zeros(total)
    starts = [int(chunk * STEP / FRAME_SHIFT + 0.5) for chunk in range(num_chunks)]
    for chunk, start in enumerate(starts):
        active[start:start + num_frames] += labels[chunk].sum(-1)
        covered[start:start + num_frames] += 1
    for (chunk, local), speaker in zip(pairs, assignment):
        start = starts[chunk]
        votes[start:start + num_frames, speaker] += labels[chunk, :, local]
    stop = min(total, int(num_samples / FRAME_SHIFT))
    votes, active, covered = votes[:stop], active[:stop], covered[:stop]
    count = np.floor(active / np.maximum(covered, 1) + 0.5).astype(int)
    order = np.argsort(-votes, axis=1)
    chosen = np.zeros_like(votes, dtype=bool)
    for frame in np.flatnonzero(count > 0):
        for rank in range(min(count[frame], speakers)):
            speaker = order[frame, rank]
            if votes[frame, speaker] > 0:
                chosen[frame, speaker] = True
    scale = FRAME_SHIFT / SAMPLE_RATE
    offset = FRAME_SIZE / SAMPLE_RATE / 2
    turns = []
    for speaker in range(speakers):
        edges = np.flatnonzero(np.diff(np.concatenate([[0], chosen[:, speaker].astype(int), [0]])))
        merged = []
        for begin, end in edges.reshape(-1, 2):
            start, finish = begin * scale + offset, end * scale + offset
            if merged and start - merged[-1][1] <= MIN_DURATION_OFF:
                merged[-1][1] = finish
            else:
                merged.append([start, finish])
        turns += [(start, finish, speaker) for start, finish in merged if finish - start >= MIN_DURATION_ON]
    return sorted(turns)


def labeled(turns):
    names = {}
    out = []
    for start, end, speaker in turns:
        if speaker not in names:
            names[speaker] = f"S{len(names) + 1}"
        out.append({"speaker": names[speaker], "start": round(float(start), 3), "end": round(float(end), 3)})
    return out


def diarize(audio_path: str):
    import onnxruntime
    import sherpa_onnx
    audio = read_mono_16k(audio_path)
    num_samples = len(audio)
    options = onnxruntime.SessionOptions()
    options.intra_op_num_threads = 2
    session = onnxruntime.InferenceSession(SEGMENTATION_MODEL, sess_options=options, providers=["CPUExecutionProvider"])
    labels = segment(audio, session)
    del session
    extractor = sherpa_onnx.SpeakerEmbeddingExtractor(
        sherpa_onnx.SpeakerEmbeddingExtractorConfig(model=EMBEDDING_MODEL, num_threads=4))
    pairs, embeddings, clean_seconds = speaker_embeddings(audio, labels, extractor)
    del extractor, audio
    assignment = cluster(pairs, embeddings, clean_seconds)
    return labeled(reconstruct(labels, pairs, assignment, num_samples))


def main() -> int:
    reexec_in_venv()
    if len(sys.argv) != 2:
        print("사용법: diarize.py <오디오 경로>", file=sys.stderr)
        return 2
    audio_path = sys.argv[1]
    if not os.path.exists(audio_path):
        print(f"오디오 파일이 없습니다: {audio_path}", file=sys.stderr)
        return 1
    for model in (SEGMENTATION_MODEL, EMBEDDING_MODEL):
        if not os.path.exists(model):
            print(f"모델 파일이 없습니다: {model}", file=sys.stderr)
            return 1
    try:
        import onnxruntime  # noqa: F401
        import scipy  # noqa: F401
        import sherpa_onnx  # noqa: F401
    except ImportError as error:
        print(f"화자 구분 환경에 {error.name} 이 없습니다. 설정의 미팅 카드에서 화자 구분을 다시 설치합니다.", file=sys.stderr)
        return 1
    print(json.dumps(diarize(audio_path), ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
