use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};

use brotli::enc::BrotliEncoderParams;
use flate2::Compression;
use flate2::write::GzEncoder;
use jskit::{Result, bail, err};

use crate::css;
use crate::tools::{WASM_BINDGEN, WASM_OPT};
use crate::workspace::{Build, WASM, crate_folder, files_under, read, read_text, repo_folder, run, rust_folder, short_hash, size_text, write};

const PLACE: &str = "<!-- assets -->";
const ASSETS: &str = "assets";
const MODULE: &str = "page";
const FEATURES: &[&str] = &[
    "--enable-bulk-memory",
    "--enable-bulk-memory-opt",
    "--enable-call-indirect-overlong",
    "--enable-multivalue",
    "--enable-mutable-globals",
    "--enable-nontrapping-float-to-int",
    "--enable-reference-types",
    "--enable-sign-ext",
];
const SMALLER: &[&str] =
    &["-Oz", "--converge", "--low-memory-unused", "--reorder-functions", "--strip-debug", "--strip-producers", "--strip-target-features", "-o"];
const PACKABLE: &[&str] = &[".wasm", ".js", ".css", ".svg"];

pub struct Page {
    pub name: &'static str,
    pub package: &'static str,
    pub public: &'static str,
    pub base: &'static str,
    pub preload: bool,
    pub packed: bool,
    pub port: u16,
    pub api: Option<&'static str>,
}

pub const UI: Page =
    Page { name: "ui", package: "soguem-ui", public: "rust/crates/soguem-ui/public", base: "./", preload: false, packed: false, port: 5173, api: None };

pub const PWA: Page = Page {
    name: "pwa",
    package: "soguem-pwa",
    public: "rust/crates/soguem-pwa/public",
    base: "/",
    preload: true,
    packed: true,
    port: 5174,
    api: Some("127.0.0.1:47615"),
};

impl Page {
    pub fn folder(&self) -> PathBuf {
        crate_folder(self.package).join("page")
    }

    pub fn output(&self) -> PathBuf {
        rust_folder().join("dist").join(self.name)
    }
}

pub struct Assets {
    root: PathBuf,
    pub files: Vec<(String, u64)>,
}

impl Assets {
    pub fn new(root: &Path) -> Self {
        Assets { root: root.to_path_buf(), files: Vec::new() }
    }

    fn put(&mut self, path: String, content: &[u8]) -> Result<()> {
        if self.files.iter().any(|(known, _)| *known == path) {
            return Ok(());
        }
        write(&self.root.join(&path), content)?;
        self.files.push((path, content.len() as u64));
        Ok(())
    }

    pub fn add(&mut self, name: &str, content: &[u8]) -> Result<String> {
        let (stem, extension) = name.rsplit_once('.').ok_or_else(|| err!("확장자가 없는 파일입니다: {name}"))?;
        let hashed = format!("{stem}-{}.{extension}", short_hash(content));
        self.put(format!("{ASSETS}/{hashed}"), content)?;
        Ok(hashed)
    }

    fn add_public(&mut self, folder: &Path) -> Result<()> {
        for file in files_under(folder)? {
            self.put(file.strip_prefix(folder)?.to_string_lossy().into_owned(), &read(&file)?)?;
        }
        Ok(())
    }

    fn add_folder(&mut self, name: &str, folder: &Path) -> Result<String> {
        let mut files = Vec::new();
        let mut everything = Vec::new();
        for file in files_under(folder)? {
            let content = read(&file)?;
            let path = file.strip_prefix(folder)?.to_string_lossy().into_owned();
            everything.extend_from_slice(path.as_bytes());
            everything.push(0);
            everything.extend_from_slice(&content);
            files.push((path, content));
        }
        let hashed = format!("{name}-{}", short_hash(&everything));
        for (path, content) in files {
            self.put(format!("{ASSETS}/{hashed}/{path}"), &content)?;
        }
        Ok(hashed)
    }

    pub fn pack(&mut self) -> Result<()> {
        for (path, size) in self.files.clone() {
            if !path.starts_with(&format!("{ASSETS}/")) || !PACKABLE.iter().any(|extension| path.ends_with(extension)) {
                continue;
            }
            let content = read(&self.root.join(&path))?;
            for (extension, packed) in [("br", brotli_packed(&content)?), ("gz", gzip_packed(&content)?)] {
                if (packed.len() as u64) < size / 10 * 9 {
                    self.put(format!("{path}.{extension}"), &packed)?;
                }
            }
        }
        Ok(())
    }
}

fn brotli_packed(content: &[u8]) -> Result<Vec<u8>> {
    let mut packed = Vec::new();
    let params = BrotliEncoderParams { size_hint: content.len(), ..BrotliEncoderParams::default() };
    brotli::BrotliCompress(&mut &content[..], &mut packed, &params)?;
    Ok(packed)
}

fn gzip_packed(content: &[u8]) -> Result<Vec<u8>> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(content)?;
    Ok(encoder.finish()?)
}

pub struct Names {
    pub script: String,
    pub module: String,
    pub style: String,
}

fn replaced(text: &str, from: &str, to: &str) -> Result<String> {
    if !text.contains(from) {
        bail!("wasm-bindgen 이 만든 스크립트에 {from} 이 없습니다");
    }
    Ok(text.replace(from, to))
}

pub fn script(glue: &str, module: &str, snippets: Option<&str>) -> Result<String> {
    let mut text = replaced(glue, &format!("{MODULE}_bg.wasm"), module)?;
    if let Some(snippets) = snippets {
        text = replaced(&text, "./snippets/", &format!("./{snippets}/"))?;
    }
    if !text.contains("__wbg_init as default") {
        bail!("wasm-bindgen 이 만든 스크립트에 시작 함수가 없습니다");
    }
    Ok(format!("{}\n\nawait __wbg_init();\n", text.trim_end()))
}

pub fn html(template: &str, page: &Page, names: &Names) -> Result<String> {
    let line = template.lines().find(|line| line.trim() == PLACE).ok_or_else(|| err!("index.html 에 {PLACE} 줄이 없습니다"))?;
    let indent = &line[..line.len() - line.trim_start().len()];
    let address = |name: &str| format!("{}{ASSETS}/{name}", page.base);
    let mut tags = Vec::new();
    if page.preload {
        tags.push(format!(r#"<link rel="preload" as="fetch" type="application/wasm" crossorigin href="{}">"#, address(&names.module)));
    }
    tags.push(format!(r#"<script type="module" crossorigin src="{}"></script>"#, address(&names.script)));
    tags.push(format!(r#"<link rel="stylesheet" crossorigin href="{}">"#, address(&names.style)));
    Ok(template.replace(line, &tags.iter().map(|tag| format!("{indent}{tag}")).collect::<Vec<_>>().join("\n")))
}

async fn bind(page: &Page, dev: bool, scratch: &Path) -> Result<PathBuf> {
    let profile = if dev { "dev" } else { "wasm" };
    let module = Build { package: page.package, target: Some(WASM), profile, lane: "ui" }.executable().await?;
    let out = scratch.join("bind");
    let mut args: Vec<OsString> = ["--target", "web", "--no-typescript", "--out-name", MODULE, "--out-dir"].map(OsString::from).to_vec();
    args.push(out.clone().into());
    if !dev {
        args.extend(["--remove-name-section", "--remove-producers-section"].map(OsString::from));
    }
    args.push(module.into());
    run(WASM_BINDGEN.path().await?, args, &[]).await?;
    if !dev {
        let bound = out.join(format!("{MODULE}_bg.wasm"));
        let small = scratch.join("small.wasm");
        let options = FEATURES.iter().chain(SMALLER).map(Path::new);
        run(WASM_OPT.path().await?, options.chain([small.as_path(), &bound]), &[]).await?;
        std::fs::rename(&small, &bound)?;
    }
    Ok(out)
}

pub fn replaceable(folder: &Path) -> Result<bool> {
    if !folder.exists() {
        return Ok(true);
    }
    if folder.join("index.html").is_file() && folder.join(ASSETS).is_dir() {
        return Ok(true);
    }
    Ok(folder.is_dir() && std::fs::read_dir(folder)?.next().is_none())
}

fn swap(ready: &Path, out: &Path, scratch: &Path) -> Result<()> {
    if out.exists() {
        std::fs::rename(out, scratch.join("before"))?;
    }
    std::fs::rename(ready, out)?;
    Ok(())
}

pub async fn build(page: &Page, dev: bool, out: &Path) -> Result<Assets> {
    let out = &std::path::absolute(out)?;
    if !replaceable(out)? {
        bail!("{} 에 화면 빌드가 아닌 파일이 있어 덮어쓰지 않습니다", out.display());
    }
    let parent = out.parent().ok_or_else(|| err!("{} 에는 쓸 수 없습니다", out.display()))?;
    std::fs::create_dir_all(parent)?;
    let scratch = tempfile::Builder::new().prefix(&format!(".{}-", page.name)).tempdir_in(parent)?;
    let ready = scratch.path().join("ready");
    let mut assets = Assets::new(&ready);
    let own = page.folder().join("public");
    if own.is_dir() {
        assets.add_public(&own)?;
    }
    assets.add_public(&repo_folder().join(page.public))?;

    let bound = bind(page, dev, scratch.path()).await?;
    let module = assets.add(&format!("{}.wasm", page.package), &read(&bound.join(format!("{MODULE}_bg.wasm")))?)?;
    let snippets = bound.join("snippets");
    let snippets = if snippets.is_dir() { Some(assets.add_folder("snippets", &snippets)?) } else { None };
    let glue = script(&read_text(&bound.join(format!("{MODULE}.js")))?, &module, snippets.as_deref())?;
    let script = assets.add(&format!("{}.js", page.package), glue.as_bytes())?;

    let style = css::compile(&page.folder().join("styles.css"), !dev, scratch.path()).await?;
    let text = css::replace_addresses(&style.text, |address| {
        let file = style.sources.files.get(address).ok_or_else(|| err!("CSS 에 모르는 파일이 있습니다: {address}"))?;
        assets.add(&file.file_name().unwrap_or_default().to_string_lossy(), &read(file)?)
    })?;
    let style = assets.add(&format!("{}.css", page.package), text.as_bytes())?;

    let index = html(&read_text(&page.folder().join("index.html"))?, page, &Names { script, module, style })?;
    assets.put("index.html".to_owned(), index.as_bytes())?;
    if page.packed && !dev {
        assets.pack()?;
    }
    swap(&ready, out, scratch.path())?;
    Ok(assets)
}

pub struct Options {
    pub dev: bool,
    pub out: Option<PathBuf>,
}

pub fn options(args: Vec<String>) -> Result<Options> {
    let mut options = Options { dev: false, out: None };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dev" => options.dev = true,
            "--out" => options.out = Some(args.next().filter(|out| !out.is_empty()).ok_or_else(|| err!("--out 뒤에 폴더를 적어 주십시오"))?.into()),
            other => bail!("모르는 옵션입니다: {other}"),
        }
    }
    Ok(options)
}

pub fn report(out: &Path, assets: &Assets) {
    println!("▸ {}", out.display());
    let mut files = assets.files.clone();
    files.sort_by_key(|(path, size)| (path.rsplit_once('.').map(|(_, extension)| extension.to_owned()), std::cmp::Reverse(*size)));
    let width = files.iter().map(|(path, _)| path.len()).max().unwrap_or_default();
    for (path, size) in &files {
        println!("  {path:width$}  {:>11}", size_text(*size));
    }
    println!("  {:width$}  {:>11}", "", size_text(files.iter().map(|(_, size)| size).sum()));
}

pub async fn command(page: &'static Page, args: Vec<String>) -> Result<i32> {
    let options = options(args)?;
    let out = options.out.unwrap_or_else(|| page.output());
    let assets = build(page, options.dev, &out).await?;
    report(&out, &assets);
    Ok(0)
}
