#[path = "support/vault.rs"]
mod vault_support;

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Once;

use indexmap::IndexMap;
use jskit::rt::{self, AbortController};
use jskit::{Result, time};
use serde_json::{Value, json};
use server_data::integrations::core::image::{ImageSize, image_size};
use server_data::integrations::wiki::add::{AddOptions, AddResult, Ingest, slugify, url_stem};
use server_data::integrations::wiki::check::{CheckOptions, check_vault};
use vault_support::{Laid, put, rules, temp};

fn vault() -> Laid {
    static FOLDERS: Once = Once::new();
    FOLDERS.call_once(|| {
        for (name, folder) in [("SOGUEM_CLI_CACHE_DIR", "tools"), ("UV_CACHE_DIR", "uv"), ("UV_PYTHON_INSTALL_DIR", "python")] {
            unsafe { std::env::set_var(name, format!("{}/wiki-add/{folder}", env!("CARGO_TARGET_TMPDIR"))) };
        }
    });
    let (folder, root) = temp("wiki-add-");
    put(&root, "vault.json", rules());
    put(&root, "raw/manifest.jsonl", "");
    Laid::open(folder, &root)
}

fn named(slug: &str) -> AddOptions {
    AddOptions { slug: Some(slug.to_owned()), ..Default::default() }
}

fn try_add(laid: &Laid, source: &str, options: AddOptions) -> Result<AddResult> {
    let options = AddOptions { today: time::from_local(2026, 10, 26, 0, 0, 0), ..options };
    let ingest = Ingest::new(&laid.vault).unwrap();
    rt::run(async { ingest.add(source, options).await })
}

fn add(laid: &Laid, source: &str, options: AddOptions) -> AddResult {
    try_add(laid, source, options).unwrap()
}

fn refused(laid: &Laid, source: &str, options: AddOptions) -> String {
    try_add(laid, source, options).unwrap_err().to_string()
}

fn manifest(laid: &Laid) -> Vec<Value> {
    laid.text("raw/manifest.jsonl").lines().filter(|line| !line.is_empty()).map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn passes(laid: &Laid) {
    assert_eq!(check_vault(&laid.vault, CheckOptions { git: Some(false) }), []);
}

fn size_of(path: &str) -> Option<ImageSize> {
    image_size(&fs::read(path).unwrap())
}

fn installed(name: &str) -> bool {
    Command::new("/usr/bin/which").arg(name).output().unwrap().status.success()
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, byte| (0..8).fold(crc ^ u32::from(*byte), |crc, _| if crc & 1 == 1 { 0xedb8_8320 ^ (crc >> 1) } else { crc >> 1 }))
}

fn adler32(bytes: &[u8]) -> u32 {
    let (a, b) = bytes.iter().fold((1u32, 0u32), |(a, b), byte| {
        let a = (a + u32::from(*byte)) % 65521;
        (a, (b + a) % 65521)
    });
    (b << 16) | a
}

fn zlib_stored(bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = bytes.chunks(0xffff).collect();
    for (at, block) in blocks.iter().enumerate() {
        let length = block.len() as u16;
        out.push(u8::from(at + 1 == blocks.len()));
        out.extend(length.to_le_bytes());
        out.extend((!length).to_le_bytes());
        out.extend(*block);
    }
    out.extend(adler32(bytes).to_be_bytes());
    out
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let chunk = |kind: &[u8], data: &[u8]| {
        let body = [kind, data].concat();
        [&(data.len() as u32).to_be_bytes()[..], &body, &crc32(&body).to_be_bytes()].concat()
    };
    let header = [&width.to_be_bytes()[..], &height.to_be_bytes(), &[8, 2, 0, 0, 0]].concat();
    let mut row = vec![255u8; 1 + width as usize * 3];
    row[0] = 0;
    let raw = row.repeat(height as usize);
    [b"\x89PNG\r\n\x1a\n".to_vec(), chunk(b"IHDR", &header), chunk(b"IDAT", &zlib_stored(&raw)), chunk(b"IEND", &[])].concat()
}

#[test]
fn slug_와_주소의_줄기_github_레포는_가지가_붙어도_레포_이름() {
    assert_eq!(slugify("Hybrid Search (2026)"), "hybrid-search-2026");
    assert_eq!(url_stem("https://www.sqlite.org/fts5.html"), "fts5");
    assert_eq!(url_stem("https://github.com/bab2min/Kiwi"), "Kiwi");
    assert_eq!(url_stem("https://github.com/o/r/tree/feature/x"), "r");
    assert_eq!(url_stem("https://github.com/o/r/blob/main/README.md"), "README");
}

#[test]
fn 글은_slug_이름으로_옮기고_장부에_한_줄을_더한다_한글_이름은_slug_가_있어야_한다() {
    let laid = vault();
    let (_src, folder) = temp("src-");
    let content = "# 메모\n한글 본문\n";
    let src = put(&folder, "메모.md", content);
    assert!(refused(&laid, &src, AddOptions::default()).contains("--slug"));
    let result = add(&laid, &src, named("memo"));
    assert_eq!(result.item, "20261026-memo");
    assert_eq!(result.files, ["raw/20261026-memo/memo.md"]);
    let record = &manifest(&laid)[0];
    assert_eq!(
        json!([record["kind"], record["via"], record["original_bytes"], record["origin"], record["added"]]),
        json!(["text", "copy", content.len(), src, "2026-10-26"])
    );
    assert!(laid.text("raw/manifest.jsonl").starts_with(r#"{"item": "20261026-memo", "added": "2026-10-26", "#));
    passes(&laid);
}

#[test]
fn 같은_원본을_두_번_넣지_않는다() {
    let laid = vault();
    let (_src, folder) = temp("src-");
    let src = put(&folder, "a.txt", "x");
    add(&laid, &src, AddOptions::default());
    assert!(refused(&laid, &src, AddOptions::default()).contains("이미 있다"));
    assert_eq!(manifest(&laid).len(), 1);
}

#[test]
fn 끊긴_호출은_변환이_끝나도_넣지_않는다() {
    let laid = vault();
    let (_src, folder) = temp("src-");
    let src = put(&folder, "a.txt", "x");
    let stop = AbortController::new();
    stop.abort();
    let options = AddOptions { signal: Some(stop.signal.clone()), ..Default::default() };
    assert!(refused(&laid, &src, options).contains("끊겨서 넣지 않았다"));
    assert!(manifest(&laid).is_empty());
}

#[test]
fn hwp_는_거절하고_아무것도_남기지_않는다() {
    let laid = vault();
    let (_src, folder) = temp("src-");
    let src = put(&folder, "report.hwp", "x");
    assert!(refused(&laid, &src, AddOptions::default()).contains("HWP"));
    assert!(manifest(&laid).is_empty());
    let left = fs::read_dir(laid.at(".cache/ingest"))
        .map_or(0, |entries| entries.filter(|entry| !entry.as_ref().unwrap().file_name().to_string_lossy().starts_with('.')).count());
    assert_eq!(left, 0);
}

fn pandoc(folder: &str) {
    let status = Command::new("pandoc").args(["in.html", "-o", "notes.docx"]).current_dir(folder).status().unwrap();
    assert!(status.success());
}

#[test]
fn docx_는_pandoc_으로_html_이_된다() {
    if !installed("pandoc") {
        return;
    }
    let laid = vault();
    let (_src, folder) = temp("src-");
    put(&folder, "in.html", "<h1>지식 저장소</h1><table><tr><td>모델</td><td>64.9</td></tr></table>");
    pandoc(&folder);
    let result = add(&laid, &format!("{folder}/notes.docx"), AddOptions::default());
    let html = laid.text(&format!("raw/{}/notes.html", result.item));
    assert!(html.contains("지식 저장소"));
    assert!(html.contains("<table"));
    assert_eq!(manifest(&laid)[0]["via"], "pandoc");
    passes(&laid);
}

#[test]
fn docx_의_그림은_html_옆_slug_media_로_꺼내고_src_는_그_상대_경로다() {
    if !installed("pandoc") {
        return;
    }
    let laid = vault();
    let (_src, folder) = temp("src-");
    put(&folder, "dot.png", png(8, 8));
    put(&folder, "in.html", r#"<p>그림</p><img src="dot.png">"#);
    pandoc(&folder);
    let result = add(&laid, &format!("{folder}/notes.docx"), AddOptions::default());
    let html = laid.text(&format!("raw/{}/notes.html", result.item));
    let sources: Vec<&str> =
        html.split("<img").skip(1).map(|rest| rest.split_once('>').unwrap().0.split_once(" src=\"").unwrap().1.split_once('"').unwrap().0).collect();
    assert_eq!(sources.len(), 1);
    assert!(sources[0].starts_with("notes_media/"), "{}", sources[0]);
    let file = format!("raw/{}/{}", result.item, sources[0]);
    assert!(Path::new(&laid.at(&file)).exists());
    assert!(result.files.contains(&file));
    passes(&laid);
}

#[test]
fn 그림은_긴_변_2000px_의_webp_로_줄인다() {
    if !installed("uv") {
        return;
    }
    let laid = vault();
    let (_src, folder) = temp("src-");
    let result = add(&laid, &put(&folder, "screen.png", png(3000, 1200)), AddOptions::default());
    assert_eq!(result.files, ["raw/20261026-screen/screen.webp"]);
    assert_eq!(size_of(&laid.at(&result.files[0])), Some(ImageSize { width: 2000, height: 800 }));
    assert_eq!(manifest(&laid)[0]["via"], "resize");
    passes(&laid);
}

fn bundle(folder: &str) -> String {
    let src = format!("{folder}/w03");
    put(&src, "slides-역사3_imgs/p004_01.jpg", png(40, 30));
    put(&src, "slides-역사3.md", "그림 1개(`slides-역사3_imgs/`).\n\n![image p4-1](slides-역사3_imgs/p004_01.jpg)\n");
    put(&src, "역사3-전사.md", "[00:00] 안녕하세요\n");
    put(&src, "강의계획서-그림/그림1.png", png(40, 30));
    put(&src, "중간정리-p1.webp", png(40, 30));
    put(&src, "중간정리.md", "![](강의계획서-그림/그림1.png)\n\n![](중간정리-p1.webp)\n");
    put(&src, ".DS_Store", "\0");
    src
}

fn renames(pairs: &[(&str, &str)]) -> Option<IndexMap<String, String>> {
    Some(pairs.iter().map(|(from, to)| ((*from).to_owned(), (*to).to_owned())).collect())
}

fn names() -> Option<IndexMap<String, String>> {
    renames(&[
        ("slides-역사3", "slides-history3"),
        ("역사3-전사", "history3-transcript"),
        ("강의계획서-그림", "syllabus-figures"),
        ("그림1", "fig1"),
        ("중간정리", "summary"),
        ("중간정리-p1", "summary-p1"),
    ])
}

fn inside(result: &AddResult) -> Vec<&str> {
    let prefix = format!("raw/{}/", result.item);
    result.files.iter().map(|file| file.strip_prefix(&prefix).unwrap()).collect()
}

#[test]
fn 영문이_아닌_이름이_남으면_넣지_않는다() {
    let laid = vault();
    let (_src, folder) = temp("src-");
    assert!(refused(&laid, &bundle(&folder), named("sec-w03")).contains("영문이 아닌 이름"));
    assert!(manifest(&laid).is_empty());
}

#[test]
fn 이름_줄기를_바꿔_옮기고_글_안의_경로도_고친다_해시는_문서의_셸_명령과_같다() {
    let laid = vault();
    let (_src, folder) = temp("src-");
    let src = bundle(&folder);
    let origin = Some("https://github.com/o/knowledge/tree/abc/raw/w03".to_owned());
    let result = add(&laid, &src, AddOptions { origin, rename: names(), ..named("sec-w03") });
    assert_eq!(result.item, "20261026-sec-w03");
    assert_eq!(
        inside(&result),
        ["history3-transcript.md", "slides-history3.md", "slides-history3_imgs/p004_01.jpg", "summary-p1.webp", "summary.md", "syllabus-figures/fig1.png"]
    );
    let slides = laid.text(&format!("raw/{}/slides-history3.md", result.item));
    assert!(slides.contains("(slides-history3_imgs/p004_01.jpg)"));
    assert!(slides.contains("`slides-history3_imgs/`"));
    assert!(!slides.contains("역사3_imgs"));
    let summary = laid.text(&format!("raw/{}/summary.md", result.item));
    assert_eq!(summary, "![](syllabus-figures/fig1.png)\n\n![](summary-p1.webp)\n");
    let record = &manifest(&laid)[0];
    assert_eq!((&record["kind"], &record["via"]), (&json!("folder"), &json!("copy")));
    let script = "find . -type f ! -name .DS_Store -print0 | LC_ALL=C sort -z | xargs -0 shasum -a 256 | shasum -a 256";
    let shell = Command::new("sh").args(["-c", script]).current_dir(&src).output().unwrap();
    assert_eq!(record["original_sha256"].as_str(), String::from_utf8(shell.stdout).unwrap().split_whitespace().next());
    passes(&laid);
}

#[test]
fn 밑줄로_시작하는_이름은_그대로_받고_점_빼기로_시작하는_이름은_거절한다() {
    let laid = vault();
    let (_src, folder) = temp("src-");
    let src = format!("{folder}/w12");
    put(&src, "code/pkg/__init__.py", "from .core import *\n");
    put(&src, "notes.md", "__init__.py 공통\n");
    let result = add(&laid, &src, named("lec-w12"));
    assert_eq!(result.files, ["raw/20261026-lec-w12/code/pkg/__init__.py", "raw/20261026-lec-w12/notes.md"]);
    passes(&laid);
    for name in [".hidden.md", "-flag.md"] {
        let (_bad, folder) = temp("src-");
        let bad = format!("{folder}/w13");
        put(&bad, name, "x\n");
        assert!(refused(&laid, &bad, named("lec-w13")).contains("영문이 아닌 이름"), "{name}");
    }
}

#[test]
fn 줄기가_본문_낱말과_겹쳐도_본문은_그대로_두고_경로_자리만_고친다() {
    let laid = vault();
    let (_src, folder) = temp("src-");
    let src = format!("{folder}/w12");
    let init = "from .core import *\n";
    let md = "그림 1개(`강의_imgs/`).\n\n![image p1-1](강의_imgs/p001_01.jpg)\n\n__init__.py 공통\n강의.md 에 정리했고 강의_imgs 폴더를 본다\n\
              [패키지](code/pkg/__init__.py) · [문서](https://example.com/강의.md) · [위](#강의)\n";
    let json = r#"{"pages":[{"blocks":[{"label":"image","image":"강의_imgs/p001_01.jpg"},{"label":"text","content":"pkg/__init__.py 공통\n강의.md"}]}]}"#;
    let layer = "                 __init__.py   공통\n강의 자료\n";
    put(&src, "강의_imgs/p001_01.jpg", png(40, 30));
    put(&src, "code/pkg/__init__.py", init);
    put(&src, "강의.md", md);
    put(&src, "강의.json", json);
    put(&src, "강의-textlayer.txt", layer);

    let rename = renames(&[("강의", "lecture"), ("강의-textlayer", "lecture-textlayer"), ("__init__", "init")]);
    let result = add(&laid, &src, AddOptions { rename, ..named("lec-w12") });
    let at = |name: &str| laid.text(&format!("raw/{}/{name}", result.item));
    assert_eq!(inside(&result), ["code/pkg/init.py", "lecture-textlayer.txt", "lecture.json", "lecture.md", "lecture_imgs/p001_01.jpg"]);
    let expected = md.replacen("(`강의_imgs/`)", "(`lecture_imgs/`)", 1).replacen("](강의_imgs/p001_01.jpg)", "](lecture_imgs/p001_01.jpg)", 1).replacen(
        "](code/pkg/__init__.py)",
        "](code/pkg/init.py)",
        1,
    );
    assert_eq!(at("lecture.md"), expected);
    assert_eq!(at("lecture.json"), json.replacen(r#""image":"강의_imgs/"#, r#""image":"lecture_imgs/"#, 1));
    assert_eq!(at("lecture-textlayer.txt"), layer);
    assert_eq!(at("code/pkg/init.py"), init);
    passes(&laid);
}

#[test]
fn 상한을_넘는_그림은_같은_이름_형식으로_줄인다() {
    if !installed("uv") {
        return;
    }
    let laid = vault();
    let (_src, folder) = temp("src-");
    let src = format!("{folder}/w04");
    put(&src, "notes.md", "![](board.png)\n");
    put(&src, "board.png", png(3000, 1200));
    let result = add(&laid, &src, named("sec-w04"));
    assert!(result.notes.contains(&"board.png 를 상한에 맞게 줄였다".to_owned()), "{:?}", result.notes);
    let board = laid.at(&format!("raw/{}/board.png", result.item));
    assert_eq!(size_of(&board), Some(ImageSize { width: 2000, height: 800 }));
    passes(&laid);
}

#[test]
fn 바뀌지_않은_파일이_든_디렉터리는_거절한다() {
    let laid = vault();
    let (_src, folder) = temp("src-");
    let src = bundle(&folder);
    put(&src, "lecture.pdf", "%PDF");
    assert!(refused(&laid, &src, AddOptions { rename: names(), ..named("sec-w03") }).contains(".pdf"));
}
