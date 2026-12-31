# /// script
# requires-python = "==3.12.*"
# dependencies = [
#     "pillow==13.0.0",
#     "trafilatura==2.3.1",
#     "truststore==0.10.5",
# ]
# ///

from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from copy import deepcopy
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import quote, urlsplit

from PIL import Image, ImageOps

RULES: dict = {"image_max_edge": 2000, "image_max_bytes": 1_000_000, "file_max_bytes": 2_000_000,
               "image_ext": {".webp", ".png", ".jpg", ".jpeg", ".gif"}}

USER_AGENT = "Mozilla/5.0 (soguem wiki add)"
GITHUB_REPO = re.compile(r"/([A-Za-z0-9-]+)/([A-Za-z0-9._-]+?)(?:\.git)?(?:/tree/(.+?))?/?")
README_NAMES = ("README.md", "readme.md", "Readme.md", "README.markdown", "README.rst", "README.txt", "README")
WEB_EXTRACT = dict(output_format="html", include_tables=True, include_links=True, include_images=False,
                   with_metadata=True, favor_recall=True)
HEADINGS = ("h1", "h2", "h3", "h4", "h5", "h6")
HEAD_MARK = re.compile(r"@@wiki-h([1-6])@@ ?")
REPEAT_MARK = re.compile(r"@@wiki-r\d+@@")
IMG_MARK = re.compile(r"@@wiki-img(\d+)@@")
INLINE_SVG = re.compile(r"<svg\b.*?</svg>", re.S | re.I)
CSS_VAR = re.compile(r"var\(\s*(--[\w-]+)\s*(?:,\s*((?:[^()]|\([^()]*\))*))?\)")
THEME = re.compile(r"prefers-color-scheme\s*:\s*(light|dark)|(?:theme|scheme|mode)\W{1,3}(light|dark)(?![\w-])"
                   r"|\.(light|dark)(?:-(?:mode|theme))?(?![\w-])", re.I)
NOT_SELECTOR = re.compile(r":not\((?:[^()]|\([^()]*\))*\)")
ICON_MAX = 64
WEB_IMAGE_EDGE = 1600
WEB_IMAGE_QUALITY = 80


class IngestError(Exception):
    pass



def _from_url(url: str, base: str, stage: Path, notes: list[str]):
    if (repo := _github_repo(url)) is not None:
        readme = _github_readme(*repo)
        if readme is not None:
            name, body = readme
            ext = Path(name).suffix.lower()
            (stage / f"{base}{'.md' if ext in ('', '.markdown') else ext}").write_bytes(body)
            return "text", "github-readme", hashlib.sha256(body).hexdigest(), len(body), None
        notes.append("레포에 README 가 없어 레포 쪽 HTML 에서 본문을 뽑았다")

    body, ctype, charset = _fetch(url)
    digest, size = hashlib.sha256(body).hexdigest(), len(body)
    if "pdf" in ctype or body[:5] == b"%PDF-":
        tmp = stage.parent / f"{stage.name}-download.pdf"
        tmp.write_bytes(body)
        return "pdf", "doc-extract", digest, size, tmp

    page = body.decode(charset or "utf-8", errors="replace")
    html, images = _extract_web(page, url)
    if not html:
        raise IngestError("본문을 찾지 못했다 — 로그인이 필요하거나 스크립트로 그리는 쪽일 수 있다")
    _fill_svg_vars(images, page, url, notes)
    html = _save_images(html, images, stage / f"{base}_imgs", notes)
    (stage / f"{base}.html").write_text(html, encoding="utf-8")
    return "web", "clean-html", digest, size, None



def _github_repo(url: str) -> tuple[str, str, str | None] | None:
    parts = urlsplit(url)
    if parts.netloc.lower() not in ("github.com", "www.github.com"):
        return None
    m = GITHUB_REPO.fullmatch(parts.path)
    return (m[1], m[2], m[3]) if m else None



def _github_readme(owner: str, repo: str, ref: str | None) -> tuple[str, bytes] | None:
    import urllib.error

    for name in README_NAMES:
        try:
            return name, _fetch(f"https://raw.githubusercontent.com/{owner}/{repo}/{quote(ref or 'HEAD')}/{name}")[0]
        except urllib.error.HTTPError as e:
            if e.code != 404:
                raise IngestError(f"raw.githubusercontent.com 이 {e.code} 를 돌려줬다") from e
    api = f"https://api.github.com/repos/{owner}/{repo}/readme" + (f"?ref={quote(ref, safe='')}" if ref else "")
    try:
        body, _, _ = _fetch(api, {"Accept": "application/vnd.github+json"})
    except urllib.error.HTTPError as e:
        if e.code == 404:
            return None
        raise IngestError(f"README 를 흔한 이름으로 못 찾았고 GitHub API 가 {e.code} 를 돌려줬다 — "
                          "403 이면 비인증 한도(IP 당 시간당 60번)다") from e
    info = json.loads(body)
    if info.get("encoding") == "base64" and info.get("content"):
        return info["name"], base64.b64decode(info["content"])
    return info["name"], _fetch(info["download_url"])[0]



def _extract_web(text: str, url: str) -> tuple[str | None, list[WebImage]]:
    import trafilatura

    text, svgs = _svg_to_img(text)
    tree = trafilatura.load_html(text)
    if tree is None:
        return None, []
    _math_to_tex(tree)
    images = _img_to_marks(tree, url, svgs)
    _mark_repeats(tree)
    html = trafilatura.extract(tree, url=url, **WEB_EXTRACT)
    if html and not re.search(r"<h[1-6][\s>]", html) and any(True for _ in tree.iter(*HEADINGS)):
        marked = deepcopy(tree)
        for h in marked.iter(*HEADINGS):
            h.text, h.tag = f"@@wiki-{h.tag}@@ {h.text or ''}", "p"
        again = trafilatura.extract(marked, url=url, **WEB_EXTRACT) or ""
        again = re.sub(r"<p(\s[^>]*)?>@@wiki-h([1-6])@@ ?(.*?)</p>", r"<h\2\1>\3</h\2>", again, flags=re.S)
        again = HEAD_MARK.sub("", again)
        if re.search(r"<h[1-6][\s>]", again):
            html = again
    return (REPEAT_MARK.sub("", html) if html else html), images



@dataclass
class WebImage:
    src: str
    alt: str
    svg: bytes | None = None



def _img_to_marks(tree, url: str, svgs: list[bytes]) -> list[WebImage]:
    from urllib.parse import urljoin

    from lxml import etree

    for pic in tree.iter("picture"):
        etree.strip_tags(pic, "source")
    etree.strip_tags(tree, "picture")
    found = [(el, next((a.tag for a in el.iterancestors() if a.tag in ("p", "figure")), None))
             for el in tree.iter("img", "object")]
    for fig in list(tree.iter("figure")):
        for cap in fig.iter("figcaption"):
            cap.tag = "p"
        for el in fig.iter():
            for k in ("class", "id"):
                if "caption" in (el.get(k) or ""):
                    del el.attrib[k]
        if fig.find(".//table") is None:
            fig.tag = "div"
    images: list[WebImage] = []
    for el, block in found:
        alt = " ".join((el.get("alt") or "").split())
        src = ((el.get("data") if el.tag == "object" else el.get("data-src") or el.get("src")) or "").strip()
        if (n := el.get("data-wiki-svg")) is not None:
            image = WebImage(f"svg-{int(n) + 1}.svg", alt, svgs[int(n)])
        elif el.tag == "object" and not (el.get("type") or "").startswith("image/"):
            continue
        elif src and not src.startswith("data:") and block and not _is_icon(el.get("width"), el.get("height")):
            image = WebImage(urljoin(url, src), alt)
        else:
            _replace_with_text(el, "")
            continue
        mark = f"@@wiki-img{len(images)}@@"
        if block == "p":
            _replace_with_text(el, mark)
        else:
            wrap = el.makeelement("p", {})
            wrap.text, wrap.tail = mark, el.tail
            el.getparent().replace(el, wrap)
        images.append(image)
    return images



def _mark_repeats(tree) -> None:
    tags = ("p", "pre", "blockquote")
    seen: set[str] = set()
    for n, el in enumerate(tree.iter(*tags)):
        if any(a.tag in tags for a in el.iterancestors()):
            continue
        text = " ".join(el.text_content().split())
        if text in seen:
            el.text = f"@@wiki-r{n}@@{(el.text or '') if el.tag == 'pre' else (el.text or '').lstrip()}"
        elif text:
            seen.add(text)



def _svg_to_img(text: str) -> tuple[str, list[bytes]]:
    import html as htmllib

    svgs: list[bytes] = []

    def swap(m: re.Match) -> str:
        svg = m[0]
        labels = " ".join(" ".join(htmllib.unescape(re.sub(r"<[^>]+>", " ", t)).split()) for t in
                          re.findall(r"<(?:text|foreignObject)\b[^>]*>(.*?)</(?:text|foreignObject)>", svg, re.S | re.I))
        if svg.lower().count("<svg") > 1 or not labels:
            return svg
        svgs.append(svg.encode())
        return f'<p><img data-wiki-svg="{len(svgs) - 1}" alt="{htmllib.escape(labels)}"></p>'

    return INLINE_SVG.sub(swap, text), svgs



def _fill_svg_vars(images: list[WebImage], page: str, url: str, notes: list[str]) -> None:
    import html as htmllib
    from urllib.parse import urljoin

    targets = [i for i in images if i.svg is not None and CSS_VAR.search(i.svg.decode())]
    if not targets:
        return
    css: list[str] = []
    for m in re.finditer(r"<style\b[^>]*>(.*?)</style>|<link\b[^>]*>", page, re.S | re.I):
        if m[1] is not None:
            css.append(m[1])
            continue
        href = re.search(r"""\bhref\s*=\s*["']?([^"'\s>]+)""", m[0], re.I)
        if not href or not re.search(r"""\brel\s*=\s*["']?[^"'>]*\bstylesheet\b""", m[0], re.I):
            continue
        src = urljoin(url, htmllib.unescape(href[1]))
        try:
            css.append(_fetch(src)[0].decode("utf-8", errors="replace"))
        except Exception as e:
            notes.append(f"svg 의 색을 찾으려던 stylesheet 를 받지 못했다: {src} ({type(e).__name__})")
    values = _css_vars("\n".join(css))
    for image in targets:
        svg = image.svg.decode()
        own = set(re.findall(r"(--[\w-]+)\s*:", svg))
        svg = _resolve_vars(svg, values, own)
        image.svg = svg.encode()
        if left := sorted({m[1] for m in CSS_VAR.finditer(svg)} - own):
            notes.append(f"{image.src} 의 CSS 변수를 쪽에서 찾지 못했다: {', '.join(left)}")



def _css_vars(css: str) -> dict[str, str]:
    css = re.sub(r"/\*.*?\*/", "", css, flags=re.S)
    picked: dict[str, tuple[tuple[int, bool], str]] = {}
    stack: list[str] = []

    def take(block: str) -> None:
        ctx = NOT_SELECTOR.sub("", " ".join(stack))
        themes = {t.lower() for m in THEME.finditer(ctx) for t in m.groups() if t}
        narrowed = any(re.match(r"@(?:media|supports|container)\b", s, re.I) and "prefers-color-scheme" not in s
                       for s in stack)
        rank = (0 if "dark" in themes else 2 if "light" in themes else 1, not narrowed)
        for decl in block.split(";"):
            if (m := re.fullmatch(r"\s*(--[\w-]+)\s*:(.*)", decl, re.S)) and (m[1] not in picked or rank >= picked[m[1]][0]):
                picked[m[1]] = (rank, re.sub(r"\s*!important\s*$", "", m[2].strip(), flags=re.I))

    start = 0
    for m in re.finditer(r"[{}]", css):
        chunk = css[start:m.start()]
        if m[0] == "{":
            head, _, prelude = chunk.rpartition(";")
            take(head)
            stack.append(prelude.strip())
        else:
            take(chunk)
            if stack:
                stack.pop()
        start = m.end()
    return {name: value for name, (_, value) in picked.items()}



def _resolve_vars(text: str, values: dict[str, str], keep: set[str], depth: int = 0) -> str:
    def swap(m: re.Match) -> str:
        if depth > 8 or m[1] in keep:
            return m[0]
        if m[1] in values:
            return _resolve_vars(values[m[1]], values, keep, depth + 1)
        return m[0] if m[2] is None else _resolve_vars(m[2].strip(), values, keep, depth + 1)

    return CSS_VAR.sub(swap, text)



def _is_icon(width: str | None, height: str | None) -> bool:
    try:
        return float(width) <= ICON_MAX and float(height) <= ICON_MAX
    except (TypeError, ValueError):
        return False



def _save_images(html: str, images: list[WebImage], folder: Path, notes: list[str]) -> str:
    import html as htmllib

    saved: dict[str, str | None] = {}

    def fetch(image: WebImage) -> str | None:
        folder.mkdir(exist_ok=True)
        if image.svg is not None:
            (folder / image.src).write_bytes(image.svg)
            return image.src
        stem = re.sub(r"[^A-Za-z0-9._-]+", "-", Path(urlsplit(image.src).path).name).strip("-.") or "image"
        is_svg = stem.lower().endswith(".svg")
        name = stem if is_svg else f"{Path(stem).stem}.webp"
        if name in saved.values():
            name = f"{len(saved) + 1}-{name}"
        out, raw = folder / name, folder.parent / f"{folder.name}-{name}.download"
        try:
            body = _fetch(image.src)[0]
            if is_svg:
                if b"<svg" not in body[:4096].lower() or len(body) > RULES['file_max_bytes']:
                    raise IngestError("svg 가 아니거나 2MB 를 넘는다")
                out.write_bytes(body)
                return name
            raw.write_bytes(body)
            with Image.open(raw) as im:
                im.verify()
            _resize(raw, out, WEB_IMAGE_EDGE, WEB_IMAGE_QUALITY)
        except Exception as e:
            out.unlink(missing_ok=True)
            notes.append(f"그림을 받지 못해 뺐다: {image.src} ({type(e).__name__})")
            return None
        finally:
            raw.unlink(missing_ok=True)
        return name

    def swap(m: re.Match) -> str:
        image = images[int(m[1])]
        if image.src not in saved:
            saved[image.src] = fetch(image)
        if saved[image.src] is None:
            return ""
        return f'<img src="{htmllib.escape(f"{folder.name}/{saved[image.src]}")}" alt="{htmllib.escape(image.alt)}"/>'

    html = IMG_MARK.sub(swap, html)
    if folder.exists() and not any(folder.iterdir()):
        folder.rmdir()
    return html



def _replace_with_text(node, text: str) -> None:
    parent, prev, tail = node.getparent(), node.getprevious(), node.tail or ""
    if prev is not None:
        prev.tail = (prev.tail or "") + text + tail
    else:
        parent.text = (parent.text or "") + text + tail
    parent.remove(node)



def _math_to_tex(tree) -> None:
    for math in list(tree.iter("math")):
        ann = math.xpath('.//*[local-name()="annotation"][@encoding="application/x-tex"]')
        tex = _strip_tex_style((ann[0].text_content() if ann else math.get("alttext") or "").strip())
        if not tex:
            continue
        node = math
        while (up := node.getparent()) is not None and up.tag == "span" and \
                not up.text_content().replace(node.text_content(), "", 1).strip():
            node = up
        _replace_with_text(node, (r"\[%s\]" if math.get("display") == "block" else r"\(%s\)") % tex)



def _strip_tex_style(tex: str) -> str:
    m = re.fullmatch(r"\{\\(?:display|text)style\s*(.*)\}", tex, re.S)
    if not m:
        return tex
    depth = 0
    for ch in re.sub(r"\\[{}]", "", m[1]):
        depth += (ch == "{") - (ch == "}")
        if depth < 0:
            return tex
    return m[1].strip() if depth == 0 else tex



def _fetch(url: str, headers: dict[str, str] | None = None) -> tuple[bytes, str, str | None]:
    import truststore

    truststore.inject_into_ssl()
    import urllib.request

    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT, **(headers or {})})
    with urllib.request.urlopen(req, timeout=60) as r:
        return r.read(), r.headers.get("Content-Type", ""), r.headers.get_content_charset()



def _resize(src: Path, out: Path, edge: int | None = None, quality: int = 90) -> None:
    edge = edge or RULES["image_max_edge"]
    tmp = None
    if src.suffix.lower() == ".heic":
        tmp = Path(tempfile.mkstemp(suffix=".png")[1])
        _run(["sips", "-s", "format", "png", str(src), "--out", str(tmp)])
        src = tmp
    try:
        with Image.open(src) as im:
            im = ImageOps.exif_transpose(im)
            im.thumbnail((edge, edge))
            if im.mode not in ("RGB", "RGBA"):
                im = im.convert("RGBA" if "A" in im.getbands() else "RGB")
            for q in (q for q in (90, 85, 80, 75, 70, 60) if q <= quality):
                im.save(out, "WEBP", quality=q, method=6)
                if out.stat().st_size <= RULES['image_max_bytes']:
                    return
        raise IngestError(f"{src.name} 를 1MB 안으로 줄이지 못했다")
    finally:
        if tmp:
            tmp.unlink(missing_ok=True)



def _fit_images(stage: Path) -> list[str]:
    notes = []
    for p in stage.rglob("*"):
        if p.suffix.lower() not in RULES['image_ext'] or not p.is_file():
            continue
        with Image.open(p) as im:
            if max(im.size) <= RULES['image_max_edge'] and p.stat().st_size <= RULES['image_max_bytes']:
                continue
            im = im.copy()
        im.thumbnail((RULES['image_max_edge'], RULES['image_max_edge']))
        im.save(p, optimize=True, **({"quality": 85} if p.suffix.lower() in {".jpg", ".jpeg", ".webp"} else {}))
        notes.append(f"{p.name} 를 상한에 맞게 줄였다")
    return notes



def _run(cmd: list[str], capture: bool = False) -> str:
    r = subprocess.run(cmd, capture_output=True, text=True)
    if r.returncode != 0:
        tail = (r.stderr or r.stdout).strip().splitlines()[-5:]
        raise IngestError(f"{Path(cmd[0]).name} 실패 (exit {r.returncode}):\n  " + "\n  ".join(tail))
    return r.stdout if capture else ""



def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(prog="ingest_helper")
    ap.add_argument("--image-max-edge", type=int)
    ap.add_argument("--image-max-bytes", type=int)
    ap.add_argument("--file-max-bytes", type=int)
    ap.add_argument("--image-ext", help="쉼표로 — .webp,.png")
    sub = ap.add_subparsers(dest="cmd", required=True)
    u = sub.add_parser("url")
    u.add_argument("url")
    u.add_argument("--stage", type=Path, required=True)
    u.add_argument("--base", required=True)
    r = sub.add_parser("resize")
    r.add_argument("src", type=Path)
    r.add_argument("out", type=Path)
    r.add_argument("--edge", type=int)
    r.add_argument("--quality", type=int, default=90)
    f = sub.add_parser("fit")
    f.add_argument("stage", type=Path)
    args = ap.parse_args(argv)
    for key in ("image_max_edge", "image_max_bytes", "file_max_bytes"):
        if getattr(args, key) is not None:
            RULES[key] = getattr(args, key)
    if args.image_ext:
        RULES["image_ext"] = set(args.image_ext.split(","))
    try:
        if args.cmd == "url":
            notes: list[str] = []
            kind, via, digest, size, fetched = _from_url(args.url, args.base, args.stage, notes)
            print(json.dumps({"kind": kind, "via": via, "digest": digest, "size": size,
                              "fetched": str(fetched) if fetched else None, "notes": notes}, ensure_ascii=False))
        elif args.cmd == "resize":
            _resize(args.src, args.out, args.edge, args.quality)
        else:
            print(json.dumps({"notes": _fit_images(args.stage)}, ensure_ascii=False))
    except IngestError as e:
        print(str(e), file=sys.stderr)
        return 3
    return 0


if __name__ == "__main__":
    sys.exit(main())
