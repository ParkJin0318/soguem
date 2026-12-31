use std::collections::HashMap;
use std::path::{Path, PathBuf};

use jskit::regex::RegexExt;
use jskit::{Result, bail, err, re};

use crate::graph::{Graph, Package};
use crate::workspace::{WASM, read_text, repo_folder, write};

const NATIVE: &str = if cfg!(target_arch = "aarch64") { "aarch64-apple-darwin" } else { "x86_64-apple-darwin" };
const PROGRAMS: &[&str] = &["soguem-shell", "soguem-cli", "soguem-server", "meeting-audio"];
const PAGES: &[&str] = &["soguem-ui", "soguem-pwa"];
const OURS: &[(&str, &str)] = &[
    ("LICENSE", "soguem.txt"),
    ("rust/crates/ui-kit/theme/fonts/LICENSE-Pretendard.txt", "font-pretendard.txt"),
    ("rust/crates/soguem-pwa/styles/fonts/LICENSE-Geist.txt", "font-geist.txt"),
    ("rust/crates/soguem-pwa/styles/fonts/LICENSE-GeistMono.txt", "font-geist-mono.txt"),
    ("rust/crates/ui-session/src/generated_ui/vendor/NOTICE.md", "generated-ui.md"),
];

fn names_in(folder: &Path) -> Result<Vec<String>> {
    let entries = std::fs::read_dir(folder).map_err(|error| err!("{} 를 읽지 못했습니다: {error}", folder.display()))?;
    let mut names = entries.map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned())).collect::<Result<Vec<_>>>()?;
    names.sort();
    Ok(names)
}

fn licences_in(folder: &Path) -> Result<Vec<PathBuf>> {
    let pattern = re!(r"(?i)^(licen[cs]e|copying|notice)(\.|-|_|$)");
    Ok(names_in(folder)?.iter().filter(|name| pattern.test(name)).map(|name| folder.join(name)).filter(|path| path.is_file()).collect())
}

fn licence_files(package: &Package) -> Result<Vec<PathBuf>> {
    let root = package.folder.ancestors().find(|folder| folder.join(".cargo-ok").exists()).unwrap_or(&package.folder);
    let mut files = Vec::new();
    for folder in package.folder.ancestors().take_while(|folder| folder.starts_with(root)) {
        if files.is_empty() {
            files = licences_in(folder)?;
        }
    }
    if let Some(named) = package.license_file.as_deref().map(|name| package.folder.join(name))
        && !files.contains(&named)
    {
        files.push(named);
    }
    Ok(files)
}

pub fn crate_notices<'a>(packages: impl IntoIterator<Item = &'a Package>) -> Result<String> {
    let mut numbers: HashMap<String, usize> = HashMap::new();
    let mut texts = Vec::new();
    let mut lines = Vec::new();
    for package in packages {
        let mut found = Vec::new();
        for file in licence_files(package)? {
            let text = read_text(&file)?.trim().to_owned();
            let number = *numbers.entry(text.clone()).or_insert_with(|| {
                texts.push(text);
                texts.len()
            });
            found.push(format!("{} → 본문 {number}", file.file_name().unwrap_or_default().to_string_lossy()));
        }
        let licence = package.license.as_deref().unwrap_or(if found.is_empty() { "라이선스 표기 없음" } else { "본문 참고" });
        let found = if found.is_empty() { String::new() } else { format!(" — {}", found.join(", ")) };
        lines.push(format!("- {} {} ({licence}){found}", package.name, package.version));
    }
    let texts = texts.iter().enumerate().map(|(at, text)| format!("## 본문 {}\n\n{text}", at + 1)).collect::<Vec<_>>();
    Ok(format!("# 앱에 묶인 Rust 크레이트\n\n{}\n\n{}\n", lines.join("\n"), texts.join("\n\n")))
}

async fn sysroot() -> Result<PathBuf> {
    let output =
        tokio::process::Command::new("rustc").args(["--print", "sysroot"]).output().await.map_err(|error| err!("rustc 를 실행하지 못했습니다: {error}"))?;
    if !output.status.success() {
        bail!("rustc 의 폴더를 알아내지 못했습니다");
    }
    Ok(String::from_utf8(output.stdout)?.trim().into())
}

pub async fn command(args: Vec<String>) -> Result<i32> {
    let [out, postgres] = args.as_slice() else {
        eprintln!("쓰는 법: cargo xtask notices <내보낼 폴더> <PostgreSQL 실행본 폴더>");
        return Ok(2);
    };
    let out = Path::new(out);
    let licences = Path::new(postgres).join("share").join("licenses");
    if !licences.join("postgresql.txt").exists() {
        bail!("{} 에 PostgreSQL 고지가 없습니다. scripts/build-postgres.sh 를 다시 돌려 주십시오.", licences.display());
    }
    let repo = repo_folder();
    let mut sources: Vec<(PathBuf, String)> = OURS.iter().map(|(from, name)| (repo.join(from), (*name).to_owned())).collect();
    sources.extend(names_in(&licences)?.into_iter().map(|name| (licences.join(&name), name)));
    sources.push((sysroot().await?.join("share/doc/rust/COPYRIGHT-library.html"), "rust-standard-library.html".to_owned()));
    let mut files = Vec::new();
    for (from, name) in sources {
        if !from.exists() {
            bail!("고지 파일이 없습니다: {}", from.display());
        }
        write(&out.join(&name), read_text(&from)?)?;
        files.push(name);
    }

    let mut packages = Graph::load(NATIVE).await?.behind(PROGRAMS)?;
    packages.extend(Graph::load(WASM).await?.behind(PAGES)?);
    write(&out.join("rust.md"), crate_notices(packages.iter().filter(|package| !package.local))?)?;
    files.push("rust.md".to_owned());
    files.sort();

    let list = files.iter().map(|file| format!("- {file}")).collect::<Vec<_>>().join("\n");
    write(
        &out.join("README.txt"),
        format!("soguem 은 MIT 라이선스입니다(soguem.txt). 이 앱에 함께 실린 다른 소프트웨어의 라이선스와 고지는 아래 파일에 있습니다.\n\n{list}\n"),
    )?;
    println!("▸ 고지 {}개 → {}", files.len(), out.display());
    Ok(0)
}
