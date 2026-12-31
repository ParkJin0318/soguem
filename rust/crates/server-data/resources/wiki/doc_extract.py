# /// script
# requires-python = "==3.12.*"
# dependencies = [
#     # 3.4.0 은 paddle 저장소에 macOS arm64 휠이 없어 3.3.1 에 둔다(2026-11-23 — lock 은 풀리지만 이 맥에서 설치가 막힌다)
#     "paddlepaddle==3.3.1",
#     "paddleocr[doc-parser]==3.7.0",
#     "pypdfium2==5.15.2",
#     "python-docx==1.2.0",
# ]
#
# [[tool.uv.index]]
# name = "paddle"
# url = "https://www.paddlepaddle.org.cn/packages/stable/cpu/"
# explicit = true
#
# [tool.uv.sources]
# paddlepaddle = { index = "paddle" }
#
# [tool.uv]
# # 하위 의존성까지 판을 묶는다
# constraint-dependencies = [
#     "aiohappyeyeballs==2.7.1",
#     "aiohttp==3.14.5",
#     "aiosignal==1.4.0",
#     "aistudio-sdk==0.3.9",
#     "annotated-types==0.8.0",
#     "anyio==4.16.0",
#     "attrs==26.1.0",
#     "bce-python-sdk==0.9.79",
#     "beautifulsoup4==4.15.0",
#     "cachetools==8.0.2",
#     "certifi==2026.11.20",
#     "cffi==2.1.1",
#     "chardet==7.7.0",
#     "charset-normalizer==3.5.2",
#     "click==8.5.1",
#     "cloudpickle==3.1.3",
#     "colorlog==6.12.0",
#     "crc32c==2.9.post0",
#     "cryptography==50.0.2",
#     "cssselect==1.6.0",
#     "cssutils==2.15.0",
#     "einops==0.8.2",
#     "encutils==1.0.0",
#     "et-xmlfile==2.0.0",
#     "filelock==4.3.0",
#     "frozenlist==1.8.0",
#     "fsspec==2026.9.0",
#     "ftfy==6.3.1",
#     "future==1.0.0",
#     "h11==0.16.0",
#     "hf-xet==1.8.0",
#     "httpcore==1.0.9",
#     "httpcore2==2.16.2",
#     "httpx==0.28.1",
#     "httpx2==2.16.2",
#     "huggingface-hub==2.4.0",
#     "idna==3.20",
#     "imagesize==2.0.1",
#     "jinja2==3.1.6",
#     "jiter==0.19.0",
#     "joblib==1.6.0",
#     "latex2mathml==3.81.1",
#     "lxml==6.1.3",
#     "markupsafe==3.0.4",
#     "modelscope==1.40.3",
#     "modelscope-hub==0.7.1",
#     "more-itertools==11.2.1",
#     "multidict==7.2.1",
#     "narwhals==2.29.0",
#     "networkx==3.7",
#     "numpy==2.3.5",
#     "openai==3.57.0",
#     "opencv-contrib-python==4.10.0.84",
#     "openpyxl==3.1.5",
#     "opt-einsum==3.3.0",
#     "packaging==26.3",
#     "paddleocr==3.7.0",
#     "paddlepaddle==3.3.1",
#     "paddlex==3.7.2",
#     "pandas==3.1.1",
#     "pillow==13.0.0",
#     "premailer==3.10.0",
#     "prettytable==3.19.0",
#     "propcache==0.5.4",
#     "protobuf==7.36.2",
#     "psutil==7.2.2",
#     "py-cpuinfo==9.0.0",
#     "pyclipper==1.4.0",
#     "pycparser==3.12",
#     "pycryptodome==4.6.0",
#     "pydantic==2.14.4",
#     "pydantic-core==2.50.5",
#     "pypdfium2==5.15.2",
#     "python-bidi==0.6.12",
#     "python-dateutil==4.0.0",
#     "python-docx==1.2.0",
#     "pyyaml==6.0.2",
#     "regex==2026.11.19",
#     "requests==2.34.2",
#     "ruamel-yaml==0.19.1",
#     "safetensors==0.8.0",
#     "scikit-learn==1.9.1",
#     "scipy==1.18.1",
#     "sentencepiece==0.2.3",
#     "setuptools==84.2.1",
#     "shapely==2.2.0",
#     "six==1.17.0",
#     "sniffio==1.3.1",
#     "soupsieve==4.1.3",
#     "threadpoolctl==3.8.0",
#     "tiktoken==0.14.0",
#     "tokenizers==0.23.3",
#     "tqdm==4.70.1",
#     "truststore==0.10.5",
#     "typing-extensions==4.16.0",
#     "typing-inspection==0.4.5",
#     "tzdata==2026.6",
#     "ujson==6.1.0",
#     "urllib3==2.8.0",
#     "wcwidth==0.9.5",
#     "yarl==1.25.1",
# ]
# ///
"""PDF · PPTX · DOCX · 이미지 → 마크다운 + JSON (PaddleOCR-VL-1.6, 완전 로컬).

한 쪽을 레이아웃 모델(PP-DocLayoutV3, CPU)로 블록으로 자르고 블록마다 0.9B VLM
(mlx-vlm 서버, Apple Silicon GPU)에 인식을 맡긴다. 텍스트 레이어가 있든 없든 같은
길을 탄다 — 그림으로 박힌 슬라이드·스캔본·디지털 PDF 를 한 엔진으로 다룬다.

PaddleOCR 이 만들어 주는 마크다운을 그대로 쓰지 않고 **블록 JSON 에서 다시 조립한다.**
그래야 수식 구분자를 통일하고, 쪽마다 이미지 이름이 겹치는 것을 막고, VLM 이 반복
환각으로 뿜은 블록을 라벨 단위로 버리고 셀 수 있다. 무엇을 버렸고 무엇이 그림으로만
남았는지가 결과 머리에 숫자로 남는다 — 그 줄이 위키 쪽에 적을 「한계」의 재료다.

실행은 uv 가 위의 의존성으로 만든 이 스크립트 전용 환경에서 돈다(판은 doc_extract.py.lock).
VLM 서버는 numpy 판부터 다른 별도 환경이라 mlx_vlm_server.py 로 떼어 띄운다.
  soguem wiki extract 파일.pptx --out-dir ./out
  uv run --script --locked doc_extract.py 파일.pptx --out-dir ./out
쓰는 법은 soguem wiki extract --help.
"""
from __future__ import annotations

import argparse
import html
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request
import warnings
import zlib
from html.parser import HTMLParser
from pathlib import Path

warnings.filterwarnings("ignore")
os.environ.setdefault("PADDLE_PDX_DISABLE_MODEL_SOURCE_CHECK", "1")

HOME = Path.home()
SERVER = Path(__file__).with_name("mlx_vlm_server.py")
DEFAULT_MODEL = "mlx-community/PaddleOCR-VL-1.6-5bit"
VL_MODEL_NAME = "PaddleOCR-VL-1.6-0.9B"

OFFICE_EXT = {".pptx", ".ppt", ".odp", ".docx", ".doc", ".odt", ".xlsx", ".xls", ".ods", ".rtf"}
SLIDE_EXT = {".pptx", ".ppt", ".odp"}
IMAGE_EXT = {".png", ".jpg", ".jpeg", ".tif", ".tiff", ".webp", ".bmp"}
SKIP_LABELS = {"number", "header", "footer", "header_image", "footer_image", "aside_text"}
IMAGE_LABELS = {"image", "chart", "figure", "seal"}
TITLE_LABELS = {"paragraph_title", "doc_title", "figure_title", "table_title", "chart_title"}
FORMULA_LABELS = {"display_formula", "formula", "inline_formula"}

def server_alive(port: int) -> bool:
    try:
        with urllib.request.urlopen(f"http://localhost:{port}/v1/models", timeout=2) as r:
            return r.status == 200
    except Exception:
        return False


def ensure_server(port: int, model: str, log: Path) -> subprocess.Popen | None:
    if server_alive(port):
        print(f"[server] localhost:{port} 이미 떠 있음 — 재사용", file=sys.stderr)
        return None
    uv = os.environ.get("UV") or shutil.which("uv")
    if not uv:
        sys.exit("uv 가 없다 — VLM 서버 환경을 만들 수 없다 (brew install uv)")
    print(f"[server] mlx_vlm.server 기동 — {model} @ :{port}", file=sys.stderr)
    proc = subprocess.Popen(
        [uv, "run", "--quiet", "--system-certs", "--script", "--locked", str(SERVER), "--model", model, "--port", str(port)],
        stdout=open(log, "w"), stderr=subprocess.STDOUT,
    )
    for _ in range(600):
        if server_alive(port):
            print("[server] 준비 완료", file=sys.stderr)
            return proc
        if proc.poll() is not None:
            sys.exit(f"mlx_vlm.server 가 죽었다 — {log} 를 본다")
        time.sleep(1)
    proc.terminate()
    sys.exit(f"mlx_vlm.server 가 600초 안에 뜨지 않았다 — {log} 를 본다")


def to_pdf(src: Path, tmp: Path) -> Path:
    soffice = shutil.which("soffice") or "/Applications/LibreOffice.app/Contents/MacOS/soffice"
    if not Path(soffice).exists():
        sys.exit("LibreOffice(soffice) 가 없다: brew install --cask libreoffice")
    profile = tmp / "lo-profile"
    cmd = [soffice, f"-env:UserInstallation=file://{profile}", "--headless",
           "--convert-to", "pdf", "--outdir", str(tmp), str(src)]
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=600)
    out = tmp / (src.stem + ".pdf")
    if not out.exists():
        sys.exit(f"PDF 변환 실패: {src}\n{r.stdout}\n{r.stderr}")
    return out


def parse_pages(spec: str | None, n: int) -> list[int]:
    if not spec:
        return list(range(n))
    out: list[int] = []
    for part in spec.split(","):
        part = part.strip()
        if "-" in part:
            a, b = part.split("-", 1)
            out.extend(range(int(a) - 1, min(int(b), n)))
        elif part:
            out.append(int(part) - 1)
    return sorted({p for p in out if 0 <= p < n})


def render_pages(src: Path, pages: list[int], scale: float, tmp: Path) -> list[Path]:
    import pypdfium2 as pdfium
    doc = pdfium.PdfDocument(str(src))
    out = []
    for p in pages:
        img = doc[p].render(scale=scale).to_pil()
        path = tmp / f"page{p + 1:04d}.png"
        img.save(path)
        out.append(path)
    doc.close()
    return out


def text_layer_chars(pdf: Path) -> list[int]:
    import pypdfium2 as pdfium
    doc = pdfium.PdfDocument(str(pdf))
    out = []
    for page in doc:
        try:
            t = page.get_textpage().get_text_range()
        except Exception:
            t = ""
        out.append(len(re.sub(r"\s+", "", t)))
    doc.close()
    return out


def is_runaway(text: str) -> bool:
    raw = text.encode("utf-8")
    if len(raw) < 400:
        return False
    ratio = len(zlib.compress(raw, 6)) / len(raw)
    return ratio < 0.2


INLINE_MATH = re.compile(r"\\\((.+?)\\\)", re.S)
TOKEN_JUNK = re.compile(r"</?(fcel|ecel|lcel|ucel|xcel|nl|bos|eos)>")


def clean_text(s: str) -> str:
    s = TOKEN_JUNK.sub(" ", s)
    s = INLINE_MATH.sub(lambda m: f"${m.group(1).strip()}$", s)
    s = re.sub(r"(?m)^\s*\\\[\s*", "", s)
    s = re.sub(r"(?m)\\\]\s*$", "", s)
    s = re.sub(r"[ \t]+\n", "\n", s)
    s = re.sub(r"[ \t]{2,}", " ", s).strip()
    return s


def clean_formula(s: str) -> str:
    s = TOKEN_JUNK.sub(" ", s)
    s = s.replace("$", " ")
    s = re.sub(r"\\[\[\]()]", " ", s)
    s = re.sub(r"[ \t]+", " ", s).strip()
    return s


PHANTOM_CHAR = re.compile(r"[\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff\u2160-\u2188]")
TEXT_SPAN = re.compile(r"\\text(?:rm|bf|it)?\{[^{}]*\}")
GREEK_COEF = re.compile(r"(?:^|[+\-=(\s])\s*([\u03b1-\u03c9\u0391-\u03a9])\s+(?=[A-Za-z]_|[A-Za-z]\b|\d)")
INLINE_SPAN = re.compile(r"\$([^$\n]+?)\$")


def scan_formula(body: str) -> tuple[str, list[str], list[str]]:
    phantom: list[str] = []
    out: list[str] = []
    pos = 0
    for m in TEXT_SPAN.finditer(body):
        seg = body[pos:m.start()]
        phantom.extend(PHANTOM_CHAR.findall(seg))
        out.append(PHANTOM_CHAR.sub(lambda mm: f"⟨?{mm.group(0)}⟩", seg))
        out.append(m.group(0))
        pos = m.end()
    seg = body[pos:]
    phantom.extend(PHANTOM_CHAR.findall(seg))
    out.append(PHANTOM_CHAR.sub(lambda mm: f"⟨?{mm.group(0)}⟩", seg))
    fixed = "".join(out)
    greek = GREEK_COEF.findall(TEXT_SPAN.sub(" ", fixed))
    return fixed, phantom, greek


def scan_inline(text: str) -> tuple[str, list[str], list[str]]:
    phantom: list[str] = []
    greek: list[str] = []

    def repl(m):
        fixed, ph, gr = scan_formula(m.group(1))
        phantom.extend(ph)
        greek.extend(gr)
        return f"${fixed}$"

    return INLINE_SPAN.sub(repl, text), phantom, greek


class _Table(HTMLParser):
    def __init__(self):
        super().__init__()
        self.rows: list[list[str]] = []
        self.cur: list[str] | None = None
        self.cell: list[str] | None = None
        self.complex = False

    def handle_starttag(self, tag, attrs):
        if tag == "tr":
            self.cur = []
        elif tag in ("td", "th"):
            a = dict(attrs)
            if a.get("rowspan", "1") != "1" or a.get("colspan", "1") != "1":
                self.complex = True
            self.cell = []
        elif tag == "br" and self.cell is not None:
            self.cell.append(" ")

    def handle_endtag(self, tag):
        if tag in ("td", "th") and self.cell is not None and self.cur is not None:
            self.cur.append(re.sub(r"\s+", " ", "".join(self.cell)).strip())
            self.cell = None
        elif tag == "tr" and self.cur is not None:
            self.rows.append(self.cur)
            self.cur = None

    def handle_data(self, data):
        if self.cell is not None:
            self.cell.append(data)


def table_to_md(html_src: str) -> str:
    p = _Table()
    try:
        p.feed(html_src)
    except Exception:
        return html_src.strip()
    rows = [r for r in p.rows if r]
    if p.complex or len(rows) < 2 or len({len(r) for r in rows}) != 1:
        return html_src.strip()
    esc = lambda c: c.replace("|", "\\|")
    head = "| " + " | ".join(esc(c) for c in rows[0]) + " |"
    sep = "|" + "---|" * len(rows[0])
    body = ["| " + " | ".join(esc(c) for c in r) + " |" for r in rows[1:]]
    return "\n".join([head, sep, *body])


def order_blocks(blocks: list[dict]) -> list[dict]:
    ordered = sorted((b for b in blocks if b.get("block_order") is not None), key=lambda b: b["block_order"])
    loose = [b for b in blocks if b.get("block_order") is None]
    for b in sorted(loose, key=lambda b: (b["block_bbox"][1], b["block_bbox"][0])):
        y = b["block_bbox"][1]
        idx = len(ordered)
        for i, o in enumerate(ordered):
            if o["block_bbox"][1] > y:
                idx = i
                break
        ordered.insert(idx, b)
    return ordered


def bbox_key(b: list) -> tuple:
    return tuple(int(round(v)) for v in b)


def render_page(res: dict, images: dict, img_dir: Path, img_rel: str, page_no: int, stats: dict,
                min_image_area: float) -> tuple[str, list[dict]]:
    page_w, page_h = res.get("width") or 1, res.get("height") or 1
    img_by_bbox: dict[tuple, object] = {}
    for key, im in images.items():
        m = re.search(r"box_(\d+)_(\d+)_(\d+)_(\d+)", key)
        if m:
            img_by_bbox[tuple(int(v) for v in m.groups())] = im
    lines: list[str] = []
    out_blocks: list[dict] = []
    seq = 0
    for b in order_blocks(res.get("parsing_res_list", [])):
        label = b.get("block_label", "text")
        content = (b.get("block_content") or "").strip()
        rec = {"label": label, "bbox": b.get("block_bbox"), "order": b.get("block_order")}
        if label in SKIP_LABELS:
            stats["skipped"][label] = stats["skipped"].get(label, 0) + 1
            continue
        if label in IMAGE_LABELS:
            x1, y1, x2, y2 = b["block_bbox"]
            area_pct = 100.0 * max(0, x2 - x1) * max(0, y2 - y1) / max(1, page_w * page_h)
            if area_pct < min_image_area:
                stats["decorations"] += 1
                rec["skipped"] = "decoration"
                rec["area_pct"] = round(area_pct, 2)
                out_blocks.append(rec)
                continue
            im = img_by_bbox.get(bbox_key(b["block_bbox"]))
            if im is None:
                stats["images_missing"] += 1
                continue
            seq += 1
            name = f"p{page_no:03d}_{seq:02d}.jpg"
            img_dir.mkdir(parents=True, exist_ok=True)
            im.convert("RGB").save(img_dir / name, quality=88)
            stats["images"] += 1
            lines.append(f"![{label} p{page_no}-{seq}]({img_rel}/{name})")
            rec["image"] = f"{img_rel}/{name}"
            if content and not is_runaway(content):
                txt = re.sub(r"\s*\n\s*", " / ", clean_text(content))
                if len(txt) > 600:
                    txt = txt[:600] + " …"
                lines.append(f"> 그림 안 글자: {txt}")
                rec["text"] = txt
                stats["image_text"] += 1
            out_blocks.append(rec)
            continue
        if not content:
            continue
        if is_runaway(content):
            stats["runaway"].append((page_no, label))
            lines.append(f"<!-- 환각 블록 제거: {label} {len(content)}자 -->")
            rec["dropped"] = "runaway"
            rec["chars"] = len(content)
            out_blocks.append(rec)
            continue
        if label in FORMULA_LABELS:
            body, ph, gr = scan_formula(clean_formula(content))
            if ph:
                stats["phantom"].append((page_no, "".join(ph)))
                rec["phantom"] = ph
            if gr:
                stats["greek"].append((page_no, "".join(gr)))
                rec["greek_coef"] = gr
            lines.append(f"$$\n{body}\n$$")
            stats["formulas"] += 1
            rec["content"] = body
        elif label == "table":
            lines.append(table_to_md(content))
            stats["tables"] += 1
            rec["content"] = content
        elif label in TITLE_LABELS:
            t = clean_text(content).replace("\n", " ")
            if label == "doc_title":
                lines.append(f"## {t}")
            elif label in ("figure_title", "table_title", "chart_title"):
                lines.append(f"*{t}*")
            elif len(t) > 40:
                lines.append(f"**{t}**")
            else:
                lines.append(f"### {t}")
            rec["content"] = t
        else:
            t, ph, gr = scan_inline(clean_text(content))
            if ph:
                stats["phantom"].append((page_no, "".join(ph)))
                rec["phantom"] = ph
            if gr:
                stats["greek"].append((page_no, "".join(gr)))
                rec["greek_coef"] = gr
            lines.append(t)
            rec["content"] = t
        stats["text_blocks"] += 1
        out_blocks.append(rec)
    return "\n\n".join(lines), out_blocks


def process(src: Path, args, pipeline, out_dir: Path) -> None:
    t0 = time.time()
    ext = src.suffix.lower()
    name = args.name or src.stem
    kind = "슬라이드" if ext in SLIDE_EXT else "페이지"
    md_path = out_dir / f"{name}.md"
    json_path = out_dir / f"{name}.json"
    img_rel = f"{name}_imgs"
    img_dir = out_dir / img_rel
    if img_dir.exists():
        shutil.rmtree(img_dir)

    with tempfile.TemporaryDirectory(prefix="doc-extract-") as tmpdir:
        tmp = Path(tmpdir)
        page_map: list[int] = []
        text_chars: list[int] = []
        if ext in OFFICE_EXT:
            work: Path = to_pdf(src, tmp)
        elif ext == ".pdf":
            work = src
        elif ext in IMAGE_EXT:
            work = src
        else:
            sys.exit(f"지원하지 않는 형식: {src}")

        if work.suffix.lower() == ".pdf":
            all_chars = text_layer_chars(work)
            pages = parse_pages(args.pages, len(all_chars))
            inputs: list[str] = [str(p) for p in render_pages(work, pages, args.scale, tmp)]
            page_map = [p + 1 for p in pages]
            text_chars = [all_chars[p] for p in pages]
        else:
            inputs = [str(work)]
            page_map = [1]
            text_chars = [0]

        stats = {"text_blocks": 0, "formulas": 0, "tables": 0, "images": 0, "images_missing": 0,
                 "image_text": 0, "decorations": 0, "runaway": [], "skipped": {}, "empty_pages": [],
                 "phantom": [], "greek": []}
        sections: list[str] = []
        json_pages: list[dict] = []
        n_total = len(page_map)
        for i, r in enumerate(pipeline.predict_iter(inputs, max_new_tokens=args.max_tokens, temperature=0.0,
                                                    use_ocr_for_image_block=not args.no_image_text)):
            res = r.json["res"]
            page_no = page_map[i] if i < len(page_map) else i + 1
            md_info = r.markdown or {}
            body, blocks = render_page(res, md_info.get("markdown_images") or {}, img_dir, img_rel, page_no, stats,
                                       args.min_image_area)
            if not body.strip():
                stats["empty_pages"].append(page_no)
                body = "(추출된 블록 없음)"
            sections.append(f"## {kind} {page_no}\n\n{body}")
            json_pages.append({"page": page_no, "width": res.get("width"), "height": res.get("height"),
                               "text_layer_chars": text_chars[i] if i < len(text_chars) else None,
                               "blocks": blocks})
            print(f"  {kind} {page_no}/{page_map[-1] if page_map else n_total} · 블록 {len(blocks)}", file=sys.stderr, end="\r")
        print(file=sys.stderr)

    elapsed = time.time() - t0
    with_text = sum(1 for c in text_chars if c >= 80)
    runaway_pages = sorted({p for p, _ in stats["runaway"]})
    head = [
        f"# {name}",
        "",
        f"> 원본 `{src.name}` — {kind} {n_total}개{'' if not args.pages else f' (선택: {args.pages})'}. "
        f"PaddleOCR-VL-1.6 (PP-DocLayoutV3 + VL 0.9B, mlx-vlm) 로 {elapsed:.0f}초에 추출.",
        f"> 텍스트 레이어가 있던 {kind}: {with_text}/{n_total}. 블록 {stats['text_blocks']}개 · 수식 {stats['formulas']}개 · "
        f"표 {stats['tables']}개 · 그림 {stats['images']}개{f'(`{img_rel}/`)' if stats['images'] else ''}.",
    ]
    notes = []
    if stats["runaway"]:
        notes.append(f"반복 환각으로 버린 블록 {len(stats['runaway'])}개 ({kind} {', '.join(map(str, runaway_pages))}) — 원본에서 그 자리를 확인한다")
    if stats["empty_pages"]:
        notes.append(f"블록이 하나도 안 나온 {kind}: {', '.join(map(str, stats['empty_pages']))}")
    if stats["phantom"]:
        pages = sorted({p for p, _ in stats["phantom"]})
        chars = "".join(sorted({c for _, cs in stats["phantom"] for c in cs}))
        notes.append(f"**수식 안의 낯선 글자 {len(stats['phantom'])}곳** ({kind} {', '.join(map(str, pages))}: {chars}) — "
                     f"교재가 계수·부호 자리를 빈칸으로 정렬한 곳에서 VLM 이 빈칸과 뒤따르는 숫자를 없는 글자로 뭉갰거나"
                     f"(\" 14\"→\"Ⅴ\"), 수식 사이의 한국어를 한자로 읽은 것(\"이다\"→\"宕다\"). `⟨?글자⟩` 로 감쌌다 — "
                     f"그 자리는 원본에서 빈칸·숫자·한국어 조각 중 하나이니 값을 인용하려면 원본을 본다")
    if stats["greek"]:
        pages = sorted({p for p, _ in stats["greek"]})
        chars = "".join(sorted({c for _, cs in stats["greek"] for c in cs}))
        notes.append(f"계수 자리의 그리스 문자 {len(stats['greek'])}곳 ({kind} {', '.join(map(str, pages))}: {chars}) — "
                     f"정렬 빈칸 환각일 수 있어 바꾸지 않았다, 원본 대조")
    if stats["images"]:
        with_text = f", 그 중 {stats['image_text']}개는 안의 글자를 `그림 안 글자:` 줄로 붙였다" if stats["image_text"] else ""
        notes.append(f"그림 {stats['images']}개는 이미지로 남았다{with_text} — 도표·그래프의 뜻은 눈으로 옮긴다")
    if stats["decorations"]:
        notes.append(f"쪽 면적 {args.min_image_area}% 미만의 작은 그림 {stats['decorations']}개는 장식으로 보고 건너뛰었다")
    if stats["images_missing"]:
        notes.append(f"이미지 블록 {stats['images_missing']}개는 파일을 못 받았다")
    skipped = ", ".join(f"{k} {v}" for k, v in sorted(stats["skipped"].items()))
    if skipped:
        notes.append(f"머리글·꼬리글·쪽번호 등 건너뛴 블록: {skipped}")
    head.append("> " + (" / ".join(notes) if notes else "놓친 것 없음"))
    head.append("> 기계 추출본이라 오인식이 남는다 — 예제·정의 번호 같은 장식 라벨, 작은 첨자는 원본 대조가 필요하다. 인용할 때 바로잡되 이 파일은 고치지 않는다.")
    md_path.write_text("\n".join(head) + "\n\n" + "\n\n".join(sections) + "\n", encoding="utf-8")
    json_path.write_text(json.dumps({
        "source": str(src), "kind": kind, "engine": f"PaddleOCR-VL-1.6 via {args.model}",
        "pages": json_pages,
        "stats": {k: v for k, v in stats.items() if k != "runaway"} | {"runaway": stats["runaway"]},
    }, ensure_ascii=False, indent=1), encoding="utf-8")
    print(f"{md_path.name}: {kind} {n_total}개 · 블록 {stats['text_blocks']} · 수식 {stats['formulas']} · 표 {stats['tables']} · "
          f"그림 {stats['images']} · 환각 제거 {len(stats['runaway'])} · 낯선 글자 {len(stats['phantom'])} · "
          f"빈 {kind} {len(stats['empty_pages'])} · {elapsed:.0f}초")
    print(f"  → {md_path}")
    print(f"  → {json_path}")


def prepare(model: str, port: int) -> None:
    from huggingface_hub import snapshot_download
    from paddleocr import PaddleOCRVL

    print(f"[prepare] VL 가중치 {model}", file=sys.stderr)
    snapshot_download(repo_id=model)
    print("[prepare] 레이아웃 모델", file=sys.stderr)
    PaddleOCRVL(
        vl_rec_model_name=VL_MODEL_NAME, vl_rec_backend="mlx-vlm-server",
        vl_rec_server_url=f"http://localhost:{port}/", vl_rec_api_model_name=model,
    )
    print("[prepare] 끝", file=sys.stderr)


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("inputs", nargs="*", type=Path)
    ap.add_argument("--out-dir", type=Path, default=Path("."))
    ap.add_argument("--name", help="출력 파일 이름 (입력이 하나일 때)")
    ap.add_argument("--pages", help="'1-5,8' 처럼 1부터 세는 쪽 선택 (PDF·오피스)")
    ap.add_argument("--port", type=int, default=8111)
    ap.add_argument("--model", default=DEFAULT_MODEL, help="mlx-vlm 서버에 올릴 VL 가중치")
    ap.add_argument("--concurrency", type=int, default=1,
                    help="VL 서버 동시 요청 수. 1 이 기본 — mlx-vlm 의 연속 배칭이 동시 요청에서 블록을 퇴화시킨다(실측)")
    ap.add_argument("--max-tokens", type=int, default=2048, help="블록당 생성 상한 — 환각 폭주를 자른다")
    ap.add_argument("--scale", type=float, default=2.0, help="쪽 렌더 배율 (2.0 = 144dpi). 작은 글씨가 깨지면 2.8")
    ap.add_argument("--min-image-area", type=float, default=1.5,
                    help="이 비율(쪽 면적 %%) 미만의 그림은 장식 아이콘으로 보고 저장하지 않는다. 0 이면 전부 저장")
    ap.add_argument("--no-image-text", action="store_true",
                    help="그림 안 글자 OCR(use_ocr_for_image_block)을 끈다 — 그림 블록당 VL 호출 한 번을 아낀다")
    ap.add_argument("--keep-server", action="store_true", help="끝나도 mlx_vlm.server 를 내리지 않는다")
    ap.add_argument("--overwrite", action="store_true",
                    help="같은 이름의 출력이 있어도 덮어쓴다. 기본은 추출을 시작하기 전에 멈춘다")
    ap.add_argument("--prepare", action="store_true",
                    help="추출하지 않고 VL 가중치와 레이아웃 모델만 받아 둔다")
    args = ap.parse_args()
    if args.prepare:
        prepare(args.model, args.port)
        return
    if not args.inputs:
        ap.error("입력 파일이 필요하다")
    if args.name and len(args.inputs) > 1:
        sys.exit("--name 은 입력이 하나일 때만")
    for p in args.inputs:
        if not p.exists():
            sys.exit(f"없는 파일: {p}")
    if not args.overwrite:
        stems = [args.name or p.stem for p in args.inputs]
        taken = [t for s in stems for t in (args.out_dir / f"{s}.md", args.out_dir / f"{s}.json", args.out_dir / f"{s}_imgs")
                 if t.exists()]
        if taken:
            sys.exit("이미 있는 출력: " + ", ".join(str(t) for t in taken) + "\n"
                     "덮어쓰지 않는다. 다른 --name 이나 --out-dir 을 주거나, 버려도 되는 파일이면 --overwrite 를 붙인다.")
    args.out_dir.mkdir(parents=True, exist_ok=True)

    log_dir = Path(os.environ.get("SOGUEM_WIKI_LOGS") or HOME / ".cache/soguem-cli/wiki-tools/logs")
    log_dir.mkdir(parents=True, exist_ok=True)
    proc = ensure_server(args.port, args.model, log_dir / "mlx-server.log")
    try:
        from paddleocr import PaddleOCRVL
        pipeline = PaddleOCRVL(
            vl_rec_model_name=VL_MODEL_NAME, vl_rec_backend="mlx-vlm-server",
            vl_rec_server_url=f"http://localhost:{args.port}/", vl_rec_api_model_name=args.model,
            vl_rec_max_concurrency=args.concurrency,
        )
        for src in args.inputs:
            process(src.resolve(), args, pipeline, args.out_dir.resolve())
    finally:
        if proc is not None and not args.keep_server:
            proc.terminate()
            try:
                proc.wait(10)
            except Exception:
                proc.kill()
            print("[server] 내림", file=sys.stderr)


if __name__ == "__main__":
    main()
