import argparse
import json
import os
import sys
import time
import urllib.request
import warnings
import wave
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
RESULTS = HERE / "results"
sys.path.insert(0, str(HERE.parents[1] / "rust/crates/feature-meetings/resources"))
import diarize as dz  # noqa: E402

AMI_MEETINGS = ["ES2004a", "ES2004c", "IS1009a", "IS1009c", "TS3003a", "TS3003c", "EN2002a", "EN2002c"]
AMI_AUDIO = "https://groups.inf.ed.ac.uk/ami/AMICorpusMirror/amicorpus/{0}/audio/{0}.Mix-Headset.wav"
AMI_RTTM = "https://raw.githubusercontent.com/BUTSpeechFIT/AMI-diarization-setup/main/only_words/rttms/test/{0}.rttm"


def fetch_ami() -> Path:
    folder = RESULTS / "ami"
    folder.mkdir(parents=True, exist_ok=True)
    for meeting in AMI_MEETINGS:
        for url, path in ((AMI_RTTM.format(meeting), folder / f"{meeting}.rttm"), (AMI_AUDIO.format(meeting), folder / f"{meeting}.wav")):
            if not path.exists():
                print(f"받는 중 {path.name}", file=sys.stderr)
                urllib.request.urlretrieve(url, path.with_suffix(".part"))
                path.with_suffix(".part").rename(path)
    return folder


def read_wav(path: Path):
    with wave.open(str(path)) as w:
        if w.getframerate() != dz.SAMPLE_RATE or w.getnchannels() != 1:
            return dz.read_mono_16k(str(path))
        return np.frombuffer(w.readframes(w.getnframes()), dtype=np.int16).astype(np.float32) / 32768.0


def features(wav: Path, model: Path):
    cache = RESULTS / "cache" / f"{wav.stem}.{model.stem}.s{dz.STEP / dz.SAMPLE_RATE:g}.npz"
    if cache.exists():
        d = np.load(cache)
        return d["labels"], d["pairs"], d["embeddings"], d["clean"], int(d["samples"])
    import onnxruntime
    import sherpa_onnx
    audio = read_wav(wav)
    started = time.time()
    session = onnxruntime.InferenceSession(dz.SEGMENTATION_MODEL, providers=["CPUExecutionProvider"])
    labels = dz.segment(audio, session)
    extractor = sherpa_onnx.SpeakerEmbeddingExtractor(sherpa_onnx.SpeakerEmbeddingExtractorConfig(model=str(model), num_threads=4))
    pairs, embeddings, clean = dz.speaker_embeddings(audio, labels, extractor)
    print(f"{wav.stem}: {len(audio) / dz.SAMPLE_RATE / 60:.0f}분 지문 {len(embeddings)}개 {time.time() - started:.0f}초", file=sys.stderr)
    cache.parent.mkdir(parents=True, exist_ok=True)
    np.savez_compressed(cache, labels=labels, pairs=pairs, embeddings=embeddings, clean=clean, samples=len(audio))
    return labels, pairs, embeddings, clean, len(audio)


def baseline_turns(wav: Path):
    path = RESULTS / "baseline" / f"{wav.stem}.json"
    if path.exists():
        return [tuple(turn) for turn in json.loads(path.read_text())]
    import sherpa_onnx
    config = sherpa_onnx.OfflineSpeakerDiarizationConfig(
        segmentation=sherpa_onnx.OfflineSpeakerSegmentationModelConfig(
            pyannote=sherpa_onnx.OfflineSpeakerSegmentationPyannoteModelConfig(model=dz.SEGMENTATION_MODEL)),
        embedding=sherpa_onnx.SpeakerEmbeddingExtractorConfig(
            model=os.path.join(dz.BASE, "models/3dspeaker_speech_eres2net_base_sv_zh-cn_3dspeaker_16k.onnx")),
        clustering=sherpa_onnx.FastClusteringConfig(threshold=0.8))
    result = sherpa_onnx.OfflineSpeakerDiarization(config).process(read_wav(wav)).sort_by_start_time()
    turns = [(s.start, s.end, s.speaker) for s in result]
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(turns))
    return turns


def annotation(turns):
    from pyannote.core import Annotation, Segment
    out = Annotation()
    for start, end, speaker in turns:
        out[Segment(start, end)] = str(speaker)
    return out


def reference(path: Path):
    from pyannote.core import Annotation, Segment
    out = Annotation()
    for line in path.read_text().splitlines():
        parts = line.split()
        if parts and parts[0] == "SPEAKER":
            start = float(parts[3])
            out[Segment(start, start + float(parts[4]))] = parts[7]
    return out


def speaking_time(turns):
    totals = {}
    for start, end, speaker in turns:
        totals[speaker] = totals.get(speaker, 0.0) + end - start
    return sorted(totals.values(), reverse=True)


class Tally:
    def __init__(self, label: str):
        from pyannote.metrics.diarization import DiarizationErrorRate
        self.label = label
        self.metric = DiarizationErrorRate(collar=0.0, skip_overlap=False)
        self.count_errors = []
        self.rows = []

    def add(self, name: str, ref, turns):
        detail = self.metric(ref, annotation(turns), detailed=True)
        found, truth = len({speaker for _, _, speaker in turns}), len(ref.labels())
        self.count_errors.append(found - truth)
        self.rows.append(f"{name} {found}/{truth} 혼동 {100 * detail['confusion'] / detail['total']:.0f}%")

    def line(self) -> str:
        acc = self.metric.accumulated_
        errors = np.array(self.count_errors)
        return (f"{self.label}: DER {100 * abs(self.metric):.1f} 혼동 {100 * acc['confusion'] / acc['total']:.1f}"
                f" 화자 수 |오차| {np.abs(errors).mean():.2f} 치우침 {errors.mean():+.2f} (n={len(errors)})\n    " + " · ".join(self.rows))


def main() -> int:
    warnings.filterwarnings("ignore")
    parser = argparse.ArgumentParser()
    parser.add_argument("--data", action="append", default=[], type=Path)
    parser.add_argument("--fetch-ami", action="store_true")
    parser.add_argument("--model", type=Path, default=Path(dz.EMBEDDING_MODEL))
    parser.add_argument("--shares", default=str(dz.NEIGHBOR_SHARE))
    parser.add_argument("--merges", default=str(dz.MERGE_COSINE))
    parser.add_argument("--min-clean", type=float, default=dz.MIN_CLEAN_SECONDS)
    parser.add_argument("--step", type=float, default=dz.STEP / dz.SAMPLE_RATE, help="창 간격(초) — diarize.py 의 STEP 을 바꿔 본다")
    parser.add_argument("--baseline", action="store_true")
    parser.add_argument("--unlabeled", nargs="*", default=[], type=Path)
    args = parser.parse_args()
    dz.STEP = int(args.step * dz.SAMPLE_RATE)
    if args.fetch_ami:
        args.data.append(fetch_ami())

    pairs_ = [(wav, wav.with_suffix(".rttm")) for folder in args.data for wav in sorted(folder.glob("*.wav")) if wav.with_suffix(".rttm").exists()]
    settings = [(float(share), float(merge)) for share in args.shares.split(",") for merge in args.merges.split(",")]
    tallies = {setting: Tally(f"{args.model.stem} 이웃 {setting[0]} 합치기 {setting[1]}") for setting in settings}
    base = Tally("sherpa 0.8(이전)") if args.baseline else None
    for wav, rttm in pairs_:
        ref = reference(rttm)
        labels, pairs, embeddings, clean, samples = features(wav, args.model)
        for (share, merge), tally in tallies.items():
            assignment = dz.cluster(pairs, embeddings, clean, share=share, merge_cosine=merge, min_clean_seconds=args.min_clean)
            tally.add(wav.stem, ref, dz.reconstruct(labels, pairs, assignment, samples))
        if base is not None:
            base.add(wav.stem, ref, baseline_turns(wav))
    for tally in ([base] if base is not None else []) + list(tallies.values()):
        if tally.count_errors:
            print(tally.line())

    for wav in args.unlabeled:
        labels, pairs, embeddings, clean, samples = features(wav, args.model)
        for share, merge in settings:
            assignment = dz.cluster(pairs, embeddings, clean, share=share, merge_cosine=merge, min_clean_seconds=args.min_clean)
            times = speaking_time(dz.reconstruct(labels, pairs, assignment, samples))
            print(f"{wav.stem} 이웃 {share} 합치기 {merge}: 화자 {len(times)} — 말한 초 {[round(t) for t in times]}")
        if args.baseline:
            times = speaking_time(baseline_turns(wav))
            print(f"{wav.stem} sherpa 0.8(이전): 화자 {len(times)} — 말한 초 {[round(t) for t in times[:12]]}{' …' if len(times) > 12 else ''}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
