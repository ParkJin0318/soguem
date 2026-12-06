# /// script
# requires-python = ">=3.12,<3.13"
# dependencies = [
#   "torch==2.14.1",
#   "transformers==5.20.2",
#   "numpy==2.5.4",
#   "safetensors==0.8.0",
#   "huggingface-hub==2.3.0",
#   "tokenizers==0.23.3",
#   "sentencepiece",
#   "protobuf",
# ]
# ///

from __future__ import annotations

import hashlib
import os
import subprocess
import sys
from pathlib import Path


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def llama_cpp_source(cache: Path, revision: str) -> Path:
    src = cache / f"llama.cpp-{revision[:12]}"
    if not (src / "convert_hf_to_gguf.py").exists():
        src.mkdir(parents=True, exist_ok=True)
        git = lambda *a: subprocess.run(["git", "-C", str(src), *a], check=True)  # noqa: E731
        git("init", "-q")
        git("fetch", "-q", "--depth", "1", "https://github.com/ggml-org/llama.cpp", revision)
        git("checkout", "-q", "FETCH_HEAD")
    return src


def convert_kure(src: Path, model_dir: Path, out: Path) -> None:
    sys.path[:0] = [str(src / "gguf-py"), str(src)]
    import convert_hf_to_gguf
    from conversion.bert import BertModel, ModernBertModel

    def set_vocab(self):
        self.gguf_writer.add_add_bos_token(True)
        self.gguf_writer.add_add_eos_token(True)
        self.gguf_writer.add_add_sep_token(False)
        BertModel.set_vocab(self)
        self.gguf_writer.add_normalizer_lowercase(False)
        self.gguf_writer.add_normalizer_strip_accents(False)
        self.gguf_writer.add_normalizer_nfc(True)

    ModernBertModel.set_vocab = set_vocab
    ModernBertModel.get_vocab_base_pre = lambda self, tokenizer: "default"
    sys.argv = ["convert_hf_to_gguf.py", str(model_dir), "--outfile", str(out), "--outtype", "q8_0"]
    convert_hf_to_gguf.main()


def build(dest: Path) -> None:
    from huggingface_hub import snapshot_download

    want = os.environ["RERANK_SHA256"]
    if dest.exists() and sha256(dest) == want:
        print(f"이미 있다: {dest}")
        return
    model_dir = snapshot_download(os.environ["RERANK_REPO"], revision=os.environ["RERANK_REVISION"])
    tmp = dest.with_name(dest.name + ".part")
    src = llama_cpp_source(dest.parent, os.environ["LLAMA_CPP_REVISION"])
    subprocess.run([sys.executable, __file__, "--convert", str(src), model_dir, str(tmp)], check=True,
                   stdout=subprocess.DEVNULL)
    got = sha256(tmp)
    if got != want:
        raise SystemExit(f"만든 재순위 모델의 sha256 이 다릅니다: {got} (기대 {want}). {tmp} 를 남겨 둡니다")
    tmp.replace(dest)
    print(f"만들었다: {dest}")


if __name__ == "__main__":
    if sys.argv[1:2] == ["--convert"]:
        convert_kure(*map(Path, sys.argv[2:5]))
    else:
        build(Path(sys.argv[1]))
