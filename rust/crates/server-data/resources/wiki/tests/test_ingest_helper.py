import base64
import hashlib
import io
import json
import re
import sys
import urllib.error
from dataclasses import dataclass
from pathlib import Path

import lxml.html
import pytest
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import ingest_helper as ih  # noqa: E402

FIXTURES = Path(__file__).parent / "fixtures"


@dataclass
class Fetched:
    stage: Path
    files: list[str]
    record: dict
    notes: list[str]


def fetched(tmp_path: Path, url: str, base: str) -> Fetched:
    stage = tmp_path / "stage"
    stage.mkdir()
    notes: list[str] = []
    kind, via, digest, size, _ = ih._from_url(url, base, stage, notes)
    files = sorted(str(p.relative_to(stage)) for p in stage.rglob("*") if p.is_file())
    return Fetched(stage, files, {"kind": kind, "via": via, "original_sha256": digest, "original_bytes": size, "origin": url}, notes)


def fake_fetch(monkeypatch, routes: dict[str, bytes]) -> list[str]:
    calls: list[str] = []

    def fetch(url, headers=None):
        calls.append(url)
        if url not in routes:
            raise urllib.error.HTTPError(url, 404, "Not Found", {}, None)
        return routes[url], "text/html; charset=utf-8", "utf-8"

    monkeypatch.setattr(ih, "_fetch", fetch)
    return calls


def headings(html: str) -> list[str]:
    return re.findall(r"<h[1-6][^>]*>(.*?)</h[1-6]>", html, re.S)


@pytest.mark.parametrize("url, want", [
    ("https://github.com/bab2min/Kiwi", ("bab2min", "Kiwi", None)),
    ("https://github.com/bab2min/Kiwi/", ("bab2min", "Kiwi", None)),
    ("https://github.com/bab2min/Kiwi.git", ("bab2min", "Kiwi", None)),
    ("https://github.com/bab2min/Kiwi#readme", ("bab2min", "Kiwi", None)),
    ("https://github.com/o/r/tree/feature/x", ("o", "r", "feature/x")),
    ("https://github.com/o/r/blob/main/README.md", None),
    ("https://github.com/o/r/issues/1", None),
    ("https://gist.github.com/karpathy/442a6bf5", None),
])
def test_github_repo_url_forms(url, want):
    assert ih._github_repo(url) == want


def test_github_repo_is_ingested_from_readme(tmp_path, monkeypatch):
    readme = "# Kiwi\n\n## 설치\n\n- `pip install kiwipiepy`\n".encode()
    fake_fetch(monkeypatch, {"https://raw.githubusercontent.com/bab2min/Kiwi/HEAD/README.md": readme})
    r = fetched(tmp_path, "https://github.com/bab2min/Kiwi", "kiwi")
    assert r.files == ["kiwi.md"]
    assert (r.stage / r.files[0]).read_bytes() == readme
    rec = r.record
    assert (rec["origin"], rec["kind"], rec["via"]) == ("https://github.com/bab2min/Kiwi", "text", "github-readme")
    assert (rec["original_sha256"], rec["original_bytes"]) == (hashlib.sha256(readme).hexdigest(), len(readme))


def test_github_branch_readme_found_through_api(tmp_path, monkeypatch):
    readme = "Title\n=====\n\nreStructuredText README\n".encode()
    api = {"name": "README.rst", "encoding": "base64", "content": base64.b64encode(readme).decode()}
    calls = fake_fetch(monkeypatch, {
        "https://api.github.com/repos/o/r/readme?ref=feature%2Fx": json.dumps(api).encode()})
    r = fetched(tmp_path, "https://github.com/o/r/tree/feature/x", "r")
    assert r.files == ["r.rst"]
    assert calls[0] == "https://raw.githubusercontent.com/o/r/feature/x/README.md"
    assert r.record["original_sha256"] == hashlib.sha256(readme).hexdigest()


def test_github_path_without_readme_falls_back_to_page(tmp_path, monkeypatch):
    page = (FIXTURES / "sqlite-fts5.html").read_bytes()
    fake_fetch(monkeypatch, {"https://github.com/features/copilot": page})
    r = fetched(tmp_path, "https://github.com/features/copilot", "copilot")
    assert r.files == ["copilot.html"]
    assert any("README" in n for n in r.notes)
    assert (r.record["kind"], r.record["via"]) == ("web", "clean-html")


def test_page_without_content_box_keeps_headings_and_lists(tmp_path, monkeypatch):
    page = (FIXTURES / "sqlite-fts5.html").read_bytes()
    fake_fetch(monkeypatch, {"https://www.sqlite.org/fts5.html": page})
    r = fetched(tmp_path, "https://www.sqlite.org/fts5.html", "fts5")
    html = (r.stage / "fts5.html").read_text(encoding="utf-8")
    assert headings(html) == ["1. Overview of FTS5", "2. Compiling and Using FTS5",
                              "2.1. Building FTS5 as part of SQLite", "2.2. Building a Loadable Extension"]
    assert '<h1 id="overview_of_fts5">' in html and "@@wiki-" not in html
    assert "Obtain the latest SQLite code from fossil." in html and html.count("<li>") >= 5
    assert r.record["original_sha256"] == hashlib.sha256(page).hexdigest()


def test_mathml_in_hidden_span_becomes_tex(tmp_path, monkeypatch):
    page = (FIXTURES / "wikipedia-okapi-bm25.html").read_bytes()
    fake_fetch(monkeypatch, {"https://en.wikipedia.org/wiki/Okapi_BM25": page})
    r = fetched(tmp_path, "https://en.wikipedia.org/wiki/Okapi_BM25", "okapi-bm25")
    html = (r.stage / "okapi-bm25.html").read_text(encoding="utf-8")
    assert r"\(q_{1},...,q_{n}\)" in html
    assert r"\({\text{IDF}}(q_{i})=\ln \left({\frac {N-n(q_{i})+0.5}{n(q_{i})+0.5}}+1\right)\)" in html
    assert len(re.findall(r"\\\(", html)) == 11 and "displaystyle" not in html
    assert "The ranking function" in headings(html)


def png(size=(120, 30)) -> bytes:
    buf = io.BytesIO()
    Image.new("RGB", size, "white").save(buf, "PNG")
    return buf.getvalue()


FTS5 = "https://www.sqlite.org/fts5.html"
FORMULAS = [f"https://www.sqlite.org/images/fts5_formula{i}.png" for i in (1, 2, 3)]
CONTENT_SQL = "SELECT &lt;content_rowid&gt;, &lt;cols&gt; FROM &lt;content&gt; WHERE"


def test_repeated_blocks_and_images_survive(tmp_path, monkeypatch):
    page = (FIXTURES / "sqlite-fts5-repeats.html").read_bytes()
    calls = fake_fetch(monkeypatch, {FTS5: page} | {u: png() for u in FORMULAS} | {FORMULAS[0]: png((3000, 600))})
    r = fetched(tmp_path, FTS5, "fts5")
    html = (r.stage / "fts5.html").read_text(encoding="utf-8")
    assert html.count(CONTENT_SQL) == 3
    assert "@@wiki-" not in html and "Small. Fast" not in html
    imgs = ["fts5_formula1.webp", "fts5_formula2.webp", "fts5_formula3.webp", "svg-1.svg"]
    assert r.files == ["fts5.html", *(f"fts5_imgs/{n}" for n in imgs)]
    assert calls == [FTS5, *FORMULAS]
    assert '<img src="fts5_imgs/fts5_formula1.webp" alt=""/>' in html
    with Image.open(r.stage / "fts5_imgs" / "fts5_formula1.webp") as im:
        assert im.format == "WEBP" and im.size == (ih.WEB_IMAGE_EDGE, 320)
    assert re.search(r'<img src="fts5_imgs/svg-1.svg" alt="doclist 0 doclist 1 [^"]*key 1 prefix data"/>', html)
    svg = (r.stage / "fts5_imgs" / "svg-1.svg").read_text(encoding="utf-8")
    assert svg.startswith("<svg xmlns=") and 'viewBox="0 0 967.622 136.8"' in svg


def test_image_that_fails_to_download_is_dropped_with_note(tmp_path, monkeypatch):
    page = (FIXTURES / "sqlite-fts5-repeats.html").read_bytes()
    fake_fetch(monkeypatch, {FTS5: page, FORMULAS[0]: png(), FORMULAS[1]: b"<html>Not Found</html>"})
    r = fetched(tmp_path, FTS5, "fts5")
    html = (r.stage / "fts5.html").read_text(encoding="utf-8")
    assert html.count("<img ") == 2 and "@@wiki-" not in html
    assert [n for n in r.notes if "그림을 받지 못해 뺐다" in n] == [
        f"그림을 받지 못해 뺐다: {FORMULAS[1]} (UnidentifiedImageError)", f"그림을 받지 못해 뺐다: {FORMULAS[2]} (HTTPError)"]
    assert r.files == ["fts5.html", "fts5_imgs/fts5_formula1.webp",
                       "fts5_imgs/svg-1.svg"]


def test_figure_keeps_image_caption_and_svg_object(tmp_path, monkeypatch):
    para = "<p>" + "Retrieval systems keep long-term memory for language models across many sessions. " * 4 + "</p>"
    page = ("<html><head><title>Paper</title></head><body><nav><a href='/'><img src='logo.png'></a></nav><article>"
            "<h1>Paper</h1>" + para +
            '<figure class="ltx_figure"><img src="2502.14802v2/intro.png" width="476" height="197" alt="Refer to caption">'
            '<figcaption class="ltx_caption"><span class="ltx_tag">Figure 1: </span>Continual learning.</figcaption></figure>'
            + para + '<figure class="ltx_figure"><object type="image/svg+xml" data="2502.14802v2/method.svg"></object>'
            '<figcaption class="ltx_caption">Figure 2: Method overview.</figcaption></figure>' + para +
            '<figure class="ltx_table"><figcaption class="ltx_caption">Table 1: Recall by method.</figcaption>'
            "<table><tr><th>method</th><th>recall</th></tr><tr><td>A</td><td>87.1</td></tr></table></figure>" + para +
            '<p>Photo: <picture><source srcset="a.webp"><img src="b.jpg"></picture></p>' + para + "</article></body></html>")
    svg = b'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><text>x</text></svg>'
    url = "https://arxiv.org/html/2502.14802"
    calls = fake_fetch(monkeypatch, {url: page.encode(), "https://arxiv.org/html/2502.14802v2/intro.png": png(),
                                     "https://arxiv.org/html/2502.14802v2/method.svg": svg})
    r = fetched(tmp_path, url, "paper")
    html = (r.stage / "paper.html").read_text(encoding="utf-8")
    assert "Figure 1: Continual learning." in html and "Figure 2: Method overview." in html
    assert "Table 1: Recall by method." in html and "87.1" in html
    assert '<img src="paper_imgs/intro.webp" alt="Refer to caption"/>' in html
    assert (r.stage / "paper_imgs" / "method.svg").read_bytes() == svg
    assert "https://arxiv.org/html/logo.png" not in calls
    assert "https://arxiv.org/html/b.jpg" in calls
    assert any("b.jpg" in n for n in r.notes) and "@@wiki-" not in html


def test_only_content_images_become_marks():
    text, svgs = ih._svg_to_img('<p>a<svg viewBox="0 0 300 80"><path/></svg></p>'
                                    '<svg width="300" height="80"><text>x &amp; y</text></svg>'
                                    '<svg><foreignObject><p>prompt</p></foreignObject></svg>')
    assert len(svgs) == 2 and 'alt="x &amp; y"' in text and 'alt="prompt"' in text
    assert '<svg viewBox="0 0 300 80">' in text
    tree = lxml.html.fromstring(
        '<div><a href="/"><img src="logo.png"></a><p>see <img src="a.png" width="16" height="16"><img src="b.png">.</p>'
        '<figure><img data-src="c.webp" src="data:image/gif;base64,R0"></figure></div>')
    images = ih._img_to_marks(tree, "https://x.org/doc/", [])
    assert [i.src for i in images] == ["https://x.org/doc/b.png", "https://x.org/doc/c.webp"]
    assert tree.text_content() == "see @@wiki-img0@@.@@wiki-img1@@"


def test_svg_css_vars_become_light_colors(tmp_path, monkeypatch):
    css = (":root{--bg:#141413;--accent:#d97757;--fig-focal:var(--accent)}"
           "@media (prefers-color-scheme:light){:root{--bg:#faf9f5;--accent:#c15f3c}}")
    para = "<p>" + "Every change passes several review layers before it reaches users in production. " * 4 + "</p>"
    svg = ('<svg viewBox="0 0 100 40" xmlns="http://www.w3.org/2000/svg"><style>svg{--own:#123456}</style>'
           '<circle r="7" style="fill:var(--bg);stroke:var(--viz-m1)"/><rect style="fill:var(--own)"/>'
           '<path style="stroke:var(--gone)"/><text style="fill:var(--fig-focal)">fast rollback</text></svg>')
    page = ('<html><head><link rel="stylesheet" href="/static/site.css" data-precedence="next"/>'
            "<style>:is(.viz){--viz-m1:#d1cfc5}html[data-scheme=light] :is(.viz){--viz-m1:#3d3d3a}</style>"
            "</head><body><article><h1>Review</h1>" + para + svg + para + "</article></body></html>")
    url = "https://claude.dev/blog/review/"
    fake_fetch(monkeypatch, {url: page.encode(), "https://claude.dev/static/site.css": css.encode()})
    r = fetched(tmp_path, url, "review")
    out = (r.stage / "review_imgs" / "svg-1.svg").read_text(encoding="utf-8")
    assert 'style="fill:#faf9f5;stroke:#3d3d3a"' in out and 'style="fill:#c15f3c"' in out
    assert 'style="fill:var(--own)"' in out
    assert r.notes == ["svg-1.svg 의 CSS 변수를 쪽에서 찾지 못했다: --gone"]


def test_css_vars_prefer_light_then_plain_then_dark():
    css = ("/* --x:#000 */ :root{--a:#fff;--b:#eee}[data-theme=dark]{--a:#111;--c:#222}"
           "@media (max-width:600px){:root{--b:#ddd}}"
           "html:not(.dark) .chart{--d:#333 !important}.dark-mode .chart{--d:#444}"
           ".card{--e:red;.inner{--f:blue}--g:var(--e, green)}")
    assert ih._css_vars(css) == {"--a": "#fff", "--b": "#eee", "--c": "#222", "--d": "#333",
                                     "--e": "red", "--f": "blue", "--g": "var(--e, green)"}
    assert ih._resolve_vars("var(--g) var(--h, var(--a)) var(--h)", ih._css_vars(css), set()) == \
        "red #fff var(--h)"


def test_mark_repeats_skips_first_and_nested():
    tree = lxml.html.fromstring(
        "<div><p>For example:</p><blockquote><p>x</p></blockquote><p>For example:</p><pre>x</pre></div>")
    ih._mark_repeats(tree)
    assert [bool(ih.REPEAT_MARK.match(e.text or "")) for e in tree.iter("p", "pre", "blockquote")] == \
        [False, False, False, True, True]


def test_math_to_tex_replaces_only_wrapping_spans():
    tree = lxml.html.fromstring(
        '<div><p>점수 <span class="m"><span style="display: none"><math alttext="{\\displaystyle k_{1}}">'
        '<mi>k</mi></math></span><img alt="k1"></span> 와 <math display="block"><semantics><mi>b</mi>'
        '<annotation encoding="application/x-tex">b=0.75</annotation></semantics></math>.</p></div>')
    ih._math_to_tex(tree)
    assert tree.text_content() == r"점수 \(k_{1}\) 와 \[b=0.75\]."
    assert tree.find(".//img") is None and tree.find(".//p") is not None


@pytest.mark.parametrize("tex, want", [
    (r"{\displaystyle q_{1},...,q_{n}}", r"q_{1},...,q_{n}"),
    (r"{\textstyle \{x\}}", r"\{x\}"),
    (r"{\displaystyle a}{b}", r"{\displaystyle a}{b}"),
    (r"x^{2}", r"x^{2}"),
])
def test_strip_tex_style(tex, want):
    assert ih._strip_tex_style(tex) == want
