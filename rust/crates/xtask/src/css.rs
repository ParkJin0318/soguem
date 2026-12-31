use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use jskit::regex::Regex;
use jskit::{Result, bail, re};

use crate::tools::{TAILWIND, style_packages};
use crate::workspace::{read_text, run};

const BUILT_IN: &str = "tailwindcss";

fn comments() -> &'static Regex {
    re!(r"(?s)/\*.*?\*/")
}

fn imports() -> &'static Regex {
    re!(r#"@import\s+(?:url\(\s*)?["']([^"']+)["']"#)
}

fn addresses() -> &'static Regex {
    re!(r#"url\(\s*(?:"([^"]*)"|'([^']*)'|([^'")\s]+))\s*\)"#)
}

fn outside(address: &str) -> bool {
    ["data:", "http:", "https:", "//", "#", "/"].iter().any(|start| address.starts_with(start))
}

#[derive(Default)]
pub struct StyleSources {
    pub sheets: HashSet<PathBuf>,
    pub files: HashMap<String, PathBuf>,
}

impl StyleSources {
    pub fn of(entry: &Path, packages: &Path) -> Result<Self> {
        let mut sources = StyleSources::default();
        sources.visit(entry, packages)?;
        Ok(sources)
    }

    fn visit(&mut self, sheet: &Path, packages: &Path) -> Result<()> {
        let sheet = std::path::absolute(sheet)?.canonicalize()?;
        if !self.sheets.insert(sheet.clone()) {
            return Ok(());
        }
        let folder = sheet.parent().unwrap_or(Path::new("/"));
        let text = read_text(&sheet)?;
        let text = comments().replace_all(&text, "");
        for import in imports().captures_iter(&text) {
            let name = &import?[1].to_owned();
            if name == BUILT_IN || outside(name) {
                continue;
            }
            let found = [folder.join(name), packages.join(name), packages.join(name).join("index.css")].into_iter().find(|path| path.is_file());
            let Some(found) = found else { bail!("{} 가 부르는 CSS 가 없습니다: {name}", sheet.display()) };
            self.visit(&found, packages)?;
        }
        for address in addresses().captures_iter(&text) {
            let address = address?;
            let address = address.get(1).or(address.get(2)).or(address.get(3)).map_or("", |part| part.as_str());
            if outside(address) || address.ends_with(".css") {
                continue;
            }
            let file = folder.join(address).canonicalize().ok().filter(|path| path.is_file());
            let Some(file) = file else { bail!("{} 가 부르는 파일이 없습니다: {address}", sheet.display()) };
            if let Some(other) = self.files.insert(address.to_owned(), file.clone())
                && other != file
            {
                bail!("같은 주소가 다른 파일을 가리킵니다: {address}\n  {}\n  {}", other.display(), file.display());
            }
        }
        Ok(())
    }
}

pub fn replace_addresses(text: &str, mut name: impl FnMut(&str) -> Result<String>) -> Result<String> {
    let mut out = String::with_capacity(text.len());
    let mut end = 0;
    for found in addresses().captures_iter(text) {
        let found = found?;
        let Some(part) = found.get(1).or(found.get(2)).or(found.get(3)) else { continue };
        if outside(part.as_str()) {
            continue;
        }
        out.push_str(&text[end..part.start()]);
        out.push_str(&name(part.as_str())?);
        end = part.end();
    }
    out.push_str(&text[end..]);
    Ok(out)
}

pub struct Style {
    pub text: String,
    pub sources: StyleSources,
}

pub async fn compile(entry: &Path, minify: bool, scratch: &Path) -> Result<Style> {
    let packages = style_packages().await?;
    let sources = StyleSources::of(entry, &packages)?;
    let output = scratch.join("style.css");
    let folder = entry.parent().unwrap_or(Path::new("/"));
    let mut args = vec![Path::new("--cwd"), folder, Path::new("--input"), entry, Path::new("--output"), &output];
    if minify {
        args.push(Path::new("--minify"));
    }
    run(TAILWIND.path().await?, args, &[("NODE_PATH", &packages)]).await?;
    Ok(Style { text: read_text(&output)?, sources })
}
