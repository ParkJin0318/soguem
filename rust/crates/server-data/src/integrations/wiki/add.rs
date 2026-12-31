use indexmap::{IndexMap, IndexSet};
use jskit::regex::{Regex, RegexExt};
use jskit::rt::AbortSignal;
use jskit::{Error, Num, Result, err, intl, json, num, re, text, time};
use serde::Deserialize;
use serde_json::Value;
use shared_base::time_text::local_day_stamp;
use shared_content::wiki::RawRules;
pub use shared_protocol::WtError as IngestError;
use soguem_tools::app::gateway::wiki::WikiAddResult;
use soguem_tools::core::errors::wt_error;
use url::Url;

use super::lint::escape_reg_exp;
use super::page::sorted;
use super::python::{PythonTool, ToolChild, ToolRunOptions, collector, exit_text, last_lines, run_tool, thrown_text, tool_path, until_aborted};
use super::vault::{Vault, files_under, relative_path, suffix_of};
use crate::file_hash::sha256_hex;
use crate::home_path::expand_tilde;
use crate::integrations::core::image::image_size;
use crate::js_space::js_space;
use crate::sys::{self, basename, dirname, join, resolve};

const SOFFICE: &str = "/Applications/LibreOffice.app/Contents/MacOS/soffice";
const AUDIO: [&str; 10] = [".mp3", ".m4a", ".wav", ".aac", ".flac", ".ogg", ".opus", ".aiff", ".aif", ".caf"];
const VIDEO: [&str; 6] = [".mp4", ".mov", ".m4v", ".avi", ".mkv", ".webm"];
const IMAGES: [&str; 9] = [".png", ".jpg", ".jpeg", ".webp", ".gif", ".heic", ".tif", ".tiff", ".bmp"];
const SLIDES: [&str; 3] = [".pptx", ".ppt", ".odp"];
const SHEETS: [&str; 3] = [".xlsx", ".xls", ".ods"];
const DOCUMENTS: [&str; 3] = [".doc", ".odt", ".rtf"];
pub const TEXT: [&str; 24] = [
    ".md", ".txt", ".csv", ".tsv", ".json", ".jsonl", ".html", ".htm", ".xml", ".yaml", ".yml", ".py", ".ts", ".tsx", ".js", ".kt", ".kts", ".swift", ".java",
    ".go", ".rs", ".sh", ".sql", ".toml",
];
const REFUSE: [(&str, &str); 4] = [
    (".hwp", "HWP 는 변환 수단이 없다"),
    (".hwpx", "HWPX 는 변환 수단이 없다"),
    (".key", "Keynote 는 PDF 로 내보낸 뒤 넣는다"),
    (".zip", "압축은 풀어서 하나씩 넣는다"),
];
const KOREAN_FONT_HINTS: [&str; 11] = ["AppleSDGothic", "Nanum", "Noto", "Malgun", "Pretendard", "CJK", "Gothic", "Myeongjo", "Batang", "Gulim", "Dotum"];
const ABORTED: &str = "AbortError [ABORT_ERR]: The operation was aborted";
const SYSTEM_FONT: &str = "/System/Library/Fonts/AppleSDGothicNeo.ttc";

pub type AddResult = WikiAddResult;

#[derive(Clone, Default)]
pub struct AddOptions {
    pub slug: Option<String>,
    pub origin: Option<String>,
    pub ocr: Option<bool>,
    pub rename: Option<IndexMap<String, String>>,
    pub today: Option<i64>,
    pub signal: Option<AbortSignal>,
}

pub fn slugify(text: &str) -> String {
    let lower = text.to_lowercase();
    let parts: Vec<&str> = lower.split(|char: char| !(char.is_ascii_lowercase() || char.is_ascii_digit())).filter(|part| !part.is_empty()).collect();
    parts.join("-")
}

fn github_repo(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;
    if !matches!(parsed.host_str()?.to_lowercase().as_str(), "github.com" | "www.github.com") {
        return None;
    }
    re!(r"^/([A-Za-z0-9-]+)/([A-Za-z0-9._-]+?)(?:\.git)?(?:/tree/([^\n\r\x{2028}\x{2029}]+?))?/?\z").group(parsed.path(), 2)
}

pub fn url_stem(url: &str) -> String {
    if let Some(repo) = github_repo(url) {
        return repo;
    }
    let path = Url::parse(url).map_or_else(|_| url.to_owned(), |parsed| parsed.path().to_owned());
    let last = path.rsplit('/').next().unwrap_or_default();
    last.rfind('.').map_or(last, |dot| &last[..dot]).to_owned()
}

fn python_json(record: &IndexMap<String, Value>) -> String {
    let fields: Vec<String> = record.iter().map(|(key, value)| format!("{}: {}", json::stringify(key), json::stringify(value))).collect();
    format!("{{{}}}", fields.join(", "))
}

fn sha256(path: &str) -> Result<String> {
    Ok(sha256_hex(sys::read_bytes(path)?))
}

fn refused(message: impl AsRef<str>) -> Error {
    wt_error(message.as_ref(), None)
}

async fn run(command: &[String], signal: Option<&AbortSignal>, cwd: Option<&str>) -> Result<String> {
    let (stdout, write_out) = collector();
    let (stderr, write_err) = collector();
    let ended = if signal.is_some_and(AbortSignal::aborted) {
        Err(ABORTED.to_owned())
    } else {
        match ToolChild::launch(command, &[("PATH", tool_path())], cwd) {
            Ok(child) => until_aborted(child.finish(write_out, write_err), signal).await.ok_or_else(|| ABORTED.to_owned()),
            Err(error) => Err(thrown_text(&error)),
        }
    };
    let (code, failure) = match ended {
        Ok(code) => (code, String::new()),
        Err(failure) => (None, failure),
    };
    if code == Some(0) {
        return Ok(stdout.take());
    }
    let tail = last_lines(&stderr.borrow(), &stdout.borrow(), &failure);
    Err(refused(format!("{} 실패 (exit {}):\n  {tail}", basename(&command[0]), exit_text(code))))
}

fn read(path: &str) -> Result<String> {
    if sys::exists(path) { sys::read_text(path) } else { Ok(String::new()) }
}

fn is_hangul(char: char) -> bool {
    ('가'..='힣').contains(&char)
}

fn stem_of(name: &str) -> &str {
    &name[..name.len() - suffix_of(name).len()]
}

fn extension_of(path: &str) -> String {
    suffix_of(&basename(path)).to_lowercase()
}

fn renamed(name: &str, rename: &IndexMap<String, String>) -> String {
    let parts = re!(r"^([^\n\r\x{2028}\x{2029}]+?)(_imgs|_media|\.[A-Za-z0-9]+)?\z").groups(name);
    let found = parts.and_then(|parts| Some((rename.get(parts[1].as_deref()?)?, parts[2].clone().unwrap_or_default())));
    found.map_or_else(|| name.to_owned(), |(stem, tail)| format!("{stem}{tail}"))
}

fn is_known(at: &str, path: &str, known: &IndexSet<String>) -> bool {
    let joined = sys::normalize(&join(&[at, path]));
    let mut here = joined.trim_end_matches('/').to_owned();
    if here.starts_with('/') || here == ".." || here.starts_with("../") {
        return false;
    }
    while here != "." && !here.is_empty() {
        if known.contains(&here) {
            return true;
        }
        here = dirname(&here);
    }
    false
}

fn link_pattern(rename: &IndexMap<String, String>) -> Regex {
    let mut stems: Vec<&str> = rename.keys().map(String::as_str).collect();
    stems.sort_by_key(|stem| std::cmp::Reverse(text::len(stem)));
    let stems: Vec<String> = stems.into_iter().map(escape_reg_exp).collect();
    let space = js_space!();
    let folder = if stems.is_empty() { String::new() } else { format!("|({})(_imgs|_media)/", stems.join("|")) };
    let spot = format!(r#"(\]\(<)([^<>\n]+)|(\]\()([^{space}()<>]+)|((?:src|href)[{space}]*=[{space}]*["'])([^"'\n]+)"#);
    Regex::new(&format!("{spot}{folder}")).expect("escaped stems")
}

fn relink(text: &str, at: &str, rename: &IndexMap<String, String>, known: &IndexSet<String>) -> String {
    let target = |link: &str| {
        let path = &link[..link.find(['#', '?']).unwrap_or(link.len())];
        if path.is_empty() || !is_known(at, path, known) {
            return link.to_owned();
        }
        let names: Vec<String> = path.split('/').map(|name| renamed(name, rename)).collect();
        format!("{}{}", names.join("/"), &link[path.len()..])
    };
    let pattern = link_pattern(rename);
    let mut out = String::with_capacity(text.len());
    let (mut copied, mut from) = (0, 0);
    while let Ok(Some(found)) = pattern.captures_from_pos(text, from) {
        let Some(whole) = found.get(0) else { break };
        let group = |index: usize| found.get(index).map(|group| group.as_str());
        let before = text[..whole.start()].chars().next_back();
        let inside_word = before.is_some_and(|char| char.is_ascii_alphanumeric() || char == '_');
        let inside_name = before.is_some_and(|char| re!(r"^[\p{L}\p{N}._\-]\z").test(char.encode_utf8(&mut [0; 4])));
        let now = if let Some(link) = group(2) {
            format!("](<{}", target(link))
        } else if let Some(link) = group(4) {
            format!("]({}", target(link))
        } else if let (Some(attribute), Some(link), false) = (group(5), group(6), inside_word) {
            format!("{attribute}{}", target(link))
        } else if let (Some(stem), Some(tail), false) = (group(7), group(8), inside_name) {
            format!("{}{tail}/", rename[stem])
        } else {
            from = whole.start() + text[whole.start()..].chars().next().map_or(1, char::len_utf8);
            continue;
        };
        out.push_str(&text[copied..whole.start()]);
        out.push_str(&now);
        copied = whole.end();
        from = whole.end();
    }
    out.push_str(&text[copied..]);
    out
}

#[derive(Deserialize)]
struct Fetched {
    kind: String,
    via: String,
    digest: String,
    size: Num,
    fetched: Option<String>,
    notes: Vec<String>,
}

#[derive(Deserialize)]
struct Fitted {
    notes: Vec<String>,
}

fn told<T: serde::de::DeserializeOwned>(text: &str) -> Result<T> {
    let value = json::read(text).map_err(|error| err!("{error}"))?;
    Ok(serde_json::from_value(value)?)
}

struct Staging {
    ingest: String,
    item: String,
}

impl Drop for Staging {
    fn drop(&mut self) {
        for name in sys::read_dir(&self.ingest).unwrap_or_default() {
            if name.starts_with(&self.item) {
                let _ = sys::remove(&join(&[&self.ingest, &name]));
            }
        }
    }
}

struct Changing<'a> {
    base: &'a str,
    stage: &'a str,
    ocr: bool,
    signal: Option<&'a AbortSignal>,
}

type Origin = (String, String);

fn origin(kind: &str, via: &str) -> Origin {
    (kind.to_owned(), via.to_owned())
}

pub struct Ingest {
    vault: Vault,
    raw: String,
    rules: RawRules,
}

impl Ingest {
    pub fn new(vault: &Vault) -> Result<Self> {
        let Some(rules) = vault.rules.raw.clone() else {
            return Err(wt_error("vault.json 에 raw 규칙이 없어 원본을 넣을 수 없습니다.", Some("vault.json 에 raw 를 적으세요.")));
        };
        Ok(Ingest { raw: join(&[&vault.root, &rules.dir]), vault: vault.clone(), rules })
    }

    fn rule_args(&self, rest: &[&str]) -> Vec<String> {
        let rules = &self.rules;
        let mut args = vec![
            "--image-max-edge".to_owned(),
            rules.image_max_edge.to_string(),
            "--image-max-bytes".to_owned(),
            rules.image_max_bytes.to_string(),
            "--file-max-bytes".to_owned(),
            rules.file_max_bytes.to_string(),
            "--image-ext".to_owned(),
            rules.image_extensions.join(","),
        ];
        args.extend(rest.iter().map(|arg| (*arg).to_owned()));
        args
    }

    pub async fn add(&self, source: &str, options: AddOptions) -> Result<AddResult> {
        let is_url = re!(r"^(?i:https?)://").test(source);
        let src = if is_url { source.to_owned() } else { resolve(&[&expand_tilde(source)]) };
        let stat = if is_url { None } else { Some(sys::stat(&src).map_err(|_| refused(format!("파일이 없다: {source}")))?) };
        let is_directory = stat.as_ref().is_some_and(std::fs::Metadata::is_dir);
        if options.rename.is_some() && !is_directory {
            return Err(refused("--rename 은 디렉터리를 넣을 때만 쓴다"));
        }

        let base = options.slug.clone().unwrap_or_else(|| slugify(&if is_url { url_stem(source) } else { stem_of(&basename(&src)).to_owned() }));
        if !re!(r"^[a-z0-9]+(?:-[a-z0-9]+)*\z").test(&base) {
            return Err(refused("파일 이름에서 영문 slug 를 만들 수 없다 — --slug 로 준다(영문 소문자·숫자·하이픈)"));
        }
        let today = local_day_stamp(options.today.unwrap_or_else(time::now_ms));
        let item = format!("{}-{base}", today.replace('-', ""));
        let dest = join(&[&self.raw, &item]);
        if sys::exists(&dest) {
            return Err(refused(format!("{}/{item} 가 이미 있다. 원본은 고치지 않으니 다른 --slug 로 넣는다", self.rules.dir)));
        }

        let ingest = join(&[&self.vault.root, ".cache", "ingest"]);
        let stage = join(&[&ingest, &item]);
        sys::remove(&stage)?;
        sys::mkdir_all(&stage)?;
        let _staging = Staging { ingest, item: item.clone() };
        let signal = options.signal.as_ref();
        let work = Changing { base: &base, stage: &stage, ocr: options.ocr == Some(true), signal };
        let mut notes = Vec::new();
        let ((kind, via), digest, size) = if is_url {
            let args = self.rule_args(&["url", source, "--stage", &stage, "--base", &base]);
            let got: Fetched = told(&self.tool(PythonTool::IngestHelper, args, signal).await?)?;
            notes.extend(got.notes);
            let made = match got.fetched {
                Some(fetched) => self.convert(&fetched, &work, &mut notes).await?,
                None => (got.kind, got.via),
            };
            (made, got.digest, got.size)
        } else if is_directory {
            let (digest, size) = self.directory_digest(&src)?;
            (self.copy_directory(&src, &stage, &options.rename.clone().unwrap_or_default())?, digest, size)
        } else {
            let digest = sha256(&src)?;
            let size = Num(stat.map_or(0, |stat| stat.len()) as f64);
            (self.convert(&src, &work, &mut notes).await?, digest, size)
        };
        if self.needs_fit(&stage)? {
            let fitted: Fitted = told(&self.tool(PythonTool::IngestHelper, self.rule_args(&["fit", &stage]), signal).await?)?;
            notes.extend(fitted.notes);
        }
        let problems = self.check_stage(&stage)?;
        if !problems.is_empty() {
            return Err(refused(format!("변환 결과가 raw 규칙을 어긴다:\n  {}", problems.join("\n  "))));
        }
        let origin = options.origin.clone().unwrap_or(src);
        let mut record: IndexMap<String, Value> = IndexMap::new();
        for (key, value) in [("item", &item), ("added", &today), ("origin", &origin), ("kind", &kind), ("via", &via), ("original_sha256", &digest)] {
            record.insert(key.to_owned(), Value::from(value.as_str()));
        }
        record.insert("original_bytes".to_owned(), json::to_value(size));
        if signal.is_some_and(AbortSignal::aborted) {
            return Err(refused("끊겨서 넣지 않았다"));
        }
        sys::mkdir_all(&self.raw)?;
        sys::rename(&stage, &dest)?;
        append_line(&join(&[&self.raw, &self.rules.manifest]), &python_json(&record))?;
        let mut files: Vec<String> = files_under(&dest).iter().map(|file| relative_path(&self.vault, file)).collect();
        files.sort_by(|a, b| text::compare(a, b));
        Ok(AddResult { item, files, record, notes })
    }

    async fn tool(&self, tool: PythonTool, args: Vec<String>, signal: Option<&AbortSignal>) -> Result<String> {
        run_tool(tool, &args, ToolRunOptions { cwd: None, signal: signal.cloned() }).await
    }

    async fn convert(&self, src: &str, work: &Changing<'_>, notes: &mut Vec<String>) -> Result<Origin> {
        let Changing { base, stage, signal, .. } = *work;
        let ext = extension_of(src);
        let ext = ext.as_str();
        if let Some((_, reason)) = REFUSE.iter().find(|(refused, _)| *refused == ext) {
            return Err(refused(reason));
        }
        if ext == ".pdf" {
            self.doc_extract(src, work).await?;
            return Ok(origin("pdf", "doc-extract"));
        }
        let office = SHEETS.contains(&ext) || DOCUMENTS.contains(&ext);
        let mut input = src.to_owned();
        if SLIDES.contains(&ext) || office {
            input = join(&[&format!("{stage}-src"), &format!("{base}{ext}")]);
            sys::mkdir_all(&dirname(&input))?;
            sys::copy_file(src, &input)?;
        }
        if SLIDES.contains(&ext) {
            let pdf = self.soffice_pdf(&input, &format!("{stage}-pdf"), work).await?;
            self.check_korean_rendered(&pdf, signal).await?;
            self.doc_extract(&pdf, work).await?;
            return Ok(origin("pptx", "doc-extract"));
        }
        if ext == ".docx" {
            let (media, out, input) = (format!("--extract-media={base}_media"), format!("{base}.html"), resolve(&[&input]));
            let command = ["pandoc", "-f", "docx", "-t", "html", "--wrap=none", &media, "-o", &out, &input].map(str::to_owned);
            run(&command, signal, Some(stage)).await?;
            return Ok(origin("docx", "pandoc"));
        }
        if office {
            self.soffice("html", stage, &input, work).await?;
            return Ok(origin(if SHEETS.contains(&ext) { "xlsx" } else { "docx" }, "libreoffice"));
        }
        if AUDIO.contains(&ext) || VIDEO.contains(&ext) {
            self.transcribe(src, work, notes).await?;
            return Ok(origin(if VIDEO.contains(&ext) { "video" } else { "audio" }, "transcribe"));
        }
        if IMAGES.contains(&ext) {
            if work.ocr {
                self.doc_extract(src, work).await?;
            }
            let args = self.rule_args(&["resize", src, &join(&[stage, &format!("{base}.webp")])]);
            self.tool(PythonTool::IngestHelper, args, signal).await?;
            return Ok(origin("image", "resize"));
        }
        if TEXT.contains(&ext) {
            let limit = self.rules.file_max_bytes;
            if sys::stat(src)?.len() as i64 > limit {
                return Err(refused(format!("{} 가 {}바이트를 넘는다 — 나눠서 넣는다", basename(src), intl::number("en-US", limit as f64))));
            }
            sys::copy_file(src, &join(&[stage, &format!("{base}{ext}")]))?;
            return Ok(origin("text", "copy"));
        }
        Err(refused(format!("{ext} 를 어떻게 바꿀지 정하지 않았다 — vault 의 원본 규칙 표에 먼저 더한다")))
    }

    async fn transcribe(&self, src: &str, work: &Changing<'_>, notes: &mut Vec<String>) -> Result<()> {
        let Changing { base, stage, signal, .. } = *work;
        let args = [src, "--out-dir", stage, "--name", base].map(str::to_owned).to_vec();
        self.tool(PythonTool::Transcribe, args, signal).await?;
        let transcript = join(&[stage, &format!("{base}-transcript.md")]);
        for name in sys::read_dir(stage)?.into_iter().filter(|name| name.ends_with("-전사.md")) {
            sys::rename(&join(&[stage, &name]), &transcript)?;
        }
        let missing = re!(r"(?:^|[\n\r\x{2028}\x{2029}])transcript_missing_seconds:(?-u:\s)*([0-9]+)").group(&read(&transcript)?, 1);
        if let Some(missing) = missing.filter(|missing| num::parse(missing) > 0.0) {
            notes.push(format!("전사가 {missing}초를 채우지 못했다 — 그 구간이 실제로 무음인지 확인한다"));
        }
        Ok(())
    }

    async fn doc_extract(&self, src: &str, work: &Changing<'_>) -> Result<()> {
        let args = [src, "--out-dir", work.stage, "--name", work.base].map(str::to_owned).to_vec();
        self.tool(PythonTool::DocExtract, args, work.signal).await?;
        if basename(src).contains(is_hangul) && !read(&join(&[work.stage, &format!("{}.md", work.base)]))?.contains(is_hangul) {
            return Err(refused("파일 이름은 한글인데 추출본에 한글이 없다 — 폰트가 빠졌을 수 있다"));
        }
        Ok(())
    }

    async fn soffice(&self, format: &str, outdir: &str, src: &str, work: &Changing<'_>) -> Result<()> {
        let soffice = sys::env("SOGUEM_SOFFICE").unwrap_or_else(|| SOFFICE.to_owned());
        let profile = join(&[&dirname(&dirname(work.stage)), "lo-profile"]);
        let fonts = join(&[&profile, "user", "fonts"]);
        let font = join(&[&fonts, "AppleSDGothicNeo.ttc"]);
        if !sys::exists(&font) || sys::stat(&font)?.len() == 0 {
            sys::mkdir_all(&fonts)?;
            sys::write_file(&font, sys::read_bytes(SYSTEM_FONT)?)?;
        }
        let profile = format!("-env:UserInstallation=file://{}", resolve(&[&profile]));
        let command = [&soffice, &profile, "--headless", "--convert-to", format, "--outdir", outdir, src].map(str::to_owned);
        run(&command, work.signal, None).await?;
        Ok(())
    }

    async fn soffice_pdf(&self, src: &str, outdir: &str, work: &Changing<'_>) -> Result<String> {
        sys::mkdir_all(outdir)?;
        self.soffice("pdf", outdir, src, work).await?;
        let pdf = join(&[outdir, &format!("{}.pdf", stem_of(&basename(src)))]);
        if !sys::exists(&pdf) {
            return Err(refused("LibreOffice 가 PDF 를 만들지 못했다"));
        }
        Ok(pdf)
    }

    async fn check_korean_rendered(&self, pdf: &str, signal: Option<&AbortSignal>) -> Result<()> {
        let text = run(&["pdftotext", "-l", "5", pdf, "-"].map(str::to_owned), signal, None).await?;
        let fonts = run(&["pdffonts", pdf].map(str::to_owned), signal, None).await?;
        if text.contains(is_hangul) && !KOREAN_FONT_HINTS.iter().any(|hint| fonts.contains(hint)) {
            return Err(refused("PDF 에 한글 폰트가 박히지 않았다 — 한글이 빈칸으로 그려졌다"));
        }
        Ok(())
    }

    fn directory_files(&self, src: &str) -> Vec<String> {
        let mut files = files_under(src);
        files.retain(|file| !self.rules.ignore.contains(&basename(file)));
        files
    }

    fn directory_digest(&self, src: &str) -> Result<(String, Num)> {
        let mut rows = Vec::new();
        let mut size = 0;
        for file in self.directory_files(src) {
            rows.push((format!("./{}", sys::relative(src, &file)), sha256(&file)?));
            size += sys::stat(&file)?.len();
        }
        rows.sort();
        let text: String = rows.iter().map(|(rel, sha)| format!("{sha}  {rel}\n")).collect();
        Ok((sha256_hex(text), Num(size as f64)))
    }

    fn copy_directory(&self, src: &str, stage: &str, rename: &IndexMap<String, String>) -> Result<Origin> {
        let files = self.directory_files(src);
        let mut other = IndexSet::new();
        for file in &files {
            let ext = Some(extension_of(file)).filter(|ext| !ext.is_empty()).unwrap_or_else(|| basename(file));
            if !TEXT.contains(&ext.as_str()) && !self.rules.image_extensions.contains(&ext) {
                other.insert(ext);
            }
        }
        if !other.is_empty() {
            let other = sorted(other.iter().map(String::as_str)).join(", ");
            return Err(refused(format!("디렉터리에는 글과 그림만 둔다 — {other} 는 파일 하나씩 soguem wiki add 로 바꿔 넣는다")));
        }
        let mut known = IndexSet::new();
        let mut bad = IndexSet::new();
        let mut moves = Vec::new();
        for file in &files {
            let rel = sys::relative(src, file);
            known.extend(rel.match_indices('/').map(|(at, _)| rel[..at].to_owned()));
            let names: Vec<String> = rel.split('/').map(|name| renamed(name, rename)).collect();
            let dest = names.join("/");
            if !names.iter().all(|name| re!(r"^[A-Za-z0-9_][A-Za-z0-9._-]*\z").test(name)) {
                bad.insert(dest.clone());
            }
            moves.push((file, rel.rsplit_once('/').map_or("", |(folder, _)| folder).to_owned(), dest));
            known.insert(rel);
        }
        if !bad.is_empty() {
            let bad = sorted(bad.iter().map(String::as_str));
            let more = if bad.len() > 20 { format!("\n  … 외 {}개", bad.len() - 20) } else { String::new() };
            let shown = bad[..bad.len().min(20)].join("\n  ");
            return Err(refused(format!(
                "영문이 아닌 이름이 남았다(영문·숫자·「_」로 시작하고 영문·숫자·「._-」만 쓴다) — --rename 으로 줄기를 바꾼다:\n  {shown}{more}"
            )));
        }
        for (file, folder, dest) in moves {
            let out = join(&[stage, &dest]);
            sys::mkdir_all(&dirname(&out))?;
            if !rename.is_empty() && TEXT.contains(&extension_of(file).as_str()) {
                let text = sys::read_text(file)?;
                let now = relink(&text, &folder, rename, &known);
                if now != text {
                    sys::write_file(&out, now)?;
                    continue;
                }
            }
            sys::copy_file(file, &out)?;
        }
        Ok(origin("folder", "copy"))
    }

    fn needs_fit(&self, stage: &str) -> Result<bool> {
        for file in files_under(stage) {
            if !self.rules.image_extensions.contains(&extension_of(&file)) {
                continue;
            }
            if sys::stat(&file)?.len() as i64 > self.rules.image_max_bytes {
                return Ok(true);
            }
            let size = image_size(&sys::read_bytes(&file)?);
            if size.is_none_or(|size| size.width.max(size.height) > self.rules.image_max_edge) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn check_stage(&self, stage: &str) -> Result<Vec<String>> {
        let rules = &self.rules;
        let files = files_under(stage);
        let mut out = Vec::new();
        for file in &files {
            let (name, ext) = (basename(file), extension_of(file));
            let size = sys::stat(file)?.len() as i64;
            let bytes = intl::number("en-US", size as f64);
            if rules.forbidden_extensions.contains(&ext) {
                out.push(format!("{name}: {ext} 는 raw/ 에 둘 수 없다"));
            } else if rules.image_extensions.contains(&ext) {
                if size > rules.image_max_bytes {
                    out.push(format!("{name}: 이미지 {bytes}바이트"));
                }
            } else if size > rules.file_max_bytes {
                out.push(format!("{name}: {bytes}바이트"));
            }
        }
        if files.is_empty() {
            out.push("변환 결과가 비었다".to_owned());
        }
        Ok(out)
    }
}

fn append_line(path: &str, line: &str) -> Result<()> {
    sys::append_file(path, format!("{line}\n"))
}
