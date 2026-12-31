use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use xtask::css::{StyleSources, replace_addresses};
use xtask::page::{Assets, Names, PWA, UI, html, options, replaceable, script};
use xtask::tools::check;
use xtask::workspace::{built_executable, size_text};

fn names() -> Names {
    Names { script: "a-1.js".into(), module: "a-2.wasm".into(), style: "a-3.css".into() }
}

const TEMPLATE: &str = "<head>\n    <title>soguem</title>\n    <!-- assets -->\n  </head>\n";

#[test]
fn 맥_화면은_상대_주소로_부른다() {
    let expected = "<head>\n    <title>soguem</title>\n    <script type=\"module\" crossorigin src=\"./assets/a-1.js\"></script>\n    \
        <link rel=\"stylesheet\" crossorigin href=\"./assets/a-3.css\">\n  </head>\n";
    assert_eq!(html(TEMPLATE, &UI, &names()).unwrap(), expected);
}

#[test]
fn 휴대폰_화면은_wasm_을_미리_받고_뿌리_주소로_부른다() {
    let page = html(TEMPLATE, &PWA, &names()).unwrap();
    assert!(page.contains("<link rel=\"preload\" as=\"fetch\" type=\"application/wasm\" crossorigin href=\"/assets/a-2.wasm\">"));
    assert!(page.contains("src=\"/assets/a-1.js\""));
    assert!(page.contains("href=\"/assets/a-3.css\""));
}

#[test]
fn 자리_표시가_없는_index_html_은_거절한다() {
    assert!(html("<head></head>", &UI, &names()).is_err());
}

#[test]
fn 실제_index_html_에_자리와_정책이_있다() {
    for page in [&UI, &PWA] {
        let template = std::fs::read_to_string(page.folder().join("index.html")).unwrap();
        assert!(html(&template, page, &names()).unwrap().contains("a-1.js"));
    }
    let template = std::fs::read_to_string(UI.folder().join("index.html")).unwrap();
    assert!(template.contains("script-src 'self' 'wasm-unsafe-eval';"));
    assert!(template.contains("connect-src 'self' ipc: http://ipc.localhost ws://127.0.0.1:*"));
}

#[test]
fn 시작_스크립트는_새_이름을_부르고_스스로_시작한다() {
    let glue = "import { a } from './snippets/x/inline0.js';\nnew URL('page_bg.wasm', import.meta.url);\nexport { initSync, __wbg_init as default };\n";
    let text = script(glue, "m-1.wasm", Some("snippets-2")).unwrap();
    assert_eq!(
        text,
        "import { a } from './snippets-2/x/inline0.js';\nnew URL('m-1.wasm', import.meta.url);\nexport { initSync, __wbg_init as default };\n\nawait __wbg_init();\n"
    );
    assert!(script("export {}", "m-1.wasm", None).is_err());
}

#[test]
fn 내용이_같으면_이름이_같고_다르면_바뀐다() {
    let folder = tempfile::tempdir().unwrap();
    let mut assets = Assets::new(folder.path());
    let first = assets.add("a.css", b"one").unwrap();
    assert_eq!(assets.add("a.css", b"one").unwrap(), first);
    assert_ne!(assets.add("a.css", b"two").unwrap(), first);
    assert_eq!(assets.files.len(), 2);
    assert_eq!(std::fs::read(folder.path().join("assets").join(first)).unwrap(), b"one");
}

#[test]
fn 이름이_내용을_따르는_글과_wasm_만_줄어들_때_압축본을_곁에_둔다() {
    let folder = tempfile::tempdir().unwrap();
    let mut assets = Assets::new(folder.path());
    let content = "0123456789".repeat(400);
    let packed = ["a.wasm", "a.js", "a.css", "a.svg"].map(|name| assets.add(name, content.as_bytes()).unwrap());
    let plain = [assets.add("a.woff2", content.as_bytes()).unwrap(), assets.add("b.js", b"1").unwrap()];
    assets.pack().unwrap();
    assert_eq!(assets.files.len(), packed.len() * 3 + plain.len());
    let read = |name: &str| std::fs::read(folder.path().join("assets").join(name)).unwrap();
    for name in packed {
        let (mut brotli, mut gzip) = (Vec::new(), String::new());
        brotli::BrotliDecompress(&mut read(&format!("{name}.br")).as_slice(), &mut brotli).unwrap();
        flate2::read::GzDecoder::new(read(&format!("{name}.gz")).as_slice()).read_to_string(&mut gzip).unwrap();
        assert_eq!((brotli.as_slice(), gzip.as_str()), (content.as_bytes(), content.as_str()));
    }
}

#[test]
fn css_의_파일_주소를_부른_파일_기준으로_찾는다() {
    let folder = tempfile::tempdir().unwrap();
    let put = |path: &str, text: &str| xtask::workspace::write(&folder.path().join(path), text).unwrap();
    put("entry.css", "@import \"tailwindcss\";\n@import './theme/fonts.css';\n@import \"font-pack\";\n/* @import \"./none.css\"; */");
    put("theme/fonts.css", "a { src: url(\"./fonts/A.woff2\") format(\"woff2\"); background: url(data:image/png;base64,AA) }");
    put("theme/fonts/A.woff2", "A");
    put("packages/font-pack/index.css", "b { src: url(./files/b.woff2) }");
    put("packages/font-pack/files/b.woff2", "B");
    let sources = StyleSources::of(&folder.path().join("entry.css"), &folder.path().join("packages")).unwrap();
    assert_eq!(sources.sheets.len(), 3);
    let files: HashMap<&str, String> = sources.files.iter().map(|(address, file)| (address.as_str(), std::fs::read_to_string(file).unwrap())).collect();
    assert_eq!(files, HashMap::from([("./fonts/A.woff2", "A".to_owned()), ("./files/b.woff2", "B".to_owned())]));
}

#[test]
fn 없는_css_나_파일을_부르면_멈춘다() {
    let folder = tempfile::tempdir().unwrap();
    let entry = folder.path().join("entry.css");
    for text in ["@import \"./none.css\";", "a { src: url(./none.woff2) }"] {
        std::fs::write(&entry, text).unwrap();
        assert!(StyleSources::of(&entry, Path::new("/none")).is_err(), "{text}");
    }
}

#[test]
fn 주소만_새_이름으로_바꾼다() {
    let text = "a{src:url(./a.woff2)format(\"woff2\")}b{src:url( \"./b.woff2\" )}c{mask:url(\"data:image/svg+xml,(x)\")}d{fill:url(#d)}";
    let changed = replace_addresses(text, |address| Ok(address.replace("./", "").replace('.', "-1."))).unwrap();
    assert_eq!(changed, "a{src:url(a-1.woff2)format(\"woff2\")}b{src:url( \"b-1.woff2\" )}c{mask:url(\"data:image/svg+xml,(x)\")}d{fill:url(#d)}");
}

#[test]
fn 화면_빌드가_아닌_폴더는_덮어쓰지_않는다() {
    let folder = tempfile::tempdir().unwrap();
    assert!(replaceable(&folder.path().join("none")).unwrap());
    assert!(replaceable(folder.path()).unwrap());
    std::fs::write(folder.path().join("notes.txt"), "").unwrap();
    assert!(!replaceable(folder.path()).unwrap());
    std::fs::write(folder.path().join("index.html"), "").unwrap();
    std::fs::create_dir(folder.path().join("assets")).unwrap();
    assert!(replaceable(folder.path()).unwrap());
}

#[test]
fn 옵션을_읽는다() {
    let read = |args: &[&str]| options(args.iter().map(|arg| (*arg).to_owned()).collect());
    let options = read(&["--dev", "--out", "/tmp/x"]).unwrap();
    assert!(options.dev);
    assert_eq!(options.out.as_deref(), Some(Path::new("/tmp/x")));
    assert!(read(&["--out"]).is_err());
    assert!(read(&["--fast"]).is_err());
}

#[test]
fn 검사합이_다르면_거절한다() {
    let right = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
    assert!(check("https://example.com/a", b"hello", right).is_ok());
    assert!(check("https://example.com/a", b"hellp", right).unwrap_err().message().contains("검사합이 다릅니다"));
}

#[test]
fn 카고의_답에서_실행본을_찾는다() {
    let messages = [
        r#"{"reason":"compiler-artifact","target":{"name":"page"},"executable":null}"#,
        r#"{"reason":"compiler-artifact","target":{"name":"other"},"executable":"/t/other"}"#,
        r#"{"reason":"compiler-artifact","target":{"name":"page"},"executable":"/t/page.wasm"}"#,
        r#"{"reason":"build-finished","success":true}"#,
    ]
    .join("\n");
    assert_eq!(built_executable(&messages, "page").as_deref(), Some(Path::new("/t/page.wasm")));
    assert_eq!(built_executable(&messages, "none"), None);
}

#[test]
fn 크기를_적는다() {
    assert_eq!(size_text(90_900), "90.90 kB");
    assert_eq!(size_text(3_190_000), "3.19 MB");
}
