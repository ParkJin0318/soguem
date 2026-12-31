use std::fs;
use std::path::{Path, PathBuf};

const SKIPPED: [&str; 2] = ["dist", "vendor"];

pub fn theme(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("theme").join(name)
}

pub fn files(folder: &Path, extensions: &[&str]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).expect("폴더") {
        let path = entry.expect("파일").path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if !SKIPPED.contains(&name.as_str()) {
                found.extend(files(&path, extensions));
            }
        } else if path.extension().is_some_and(|extension| extensions.iter().any(|wanted| extension == *wanted)) {
            found.push(path);
        }
    }
    found
}

fn screens(place: &str, extension: &str) -> Vec<PathBuf> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    fs::read_dir(crates)
        .expect("크레이트 폴더")
        .map(|entry| entry.expect("크레이트").path())
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy();
            name.starts_with("ui-") || name.starts_with("view-") || name == "soguem-ui" || name == "soguem-pwa"
        })
        .map(|path| path.join(place))
        .filter(|path| path.is_dir())
        .flat_map(|path| files(&path, &[extension]))
        .collect()
}

pub fn rust() -> Vec<PathBuf> {
    screens("src", "rs")
}

pub fn sheets() -> Vec<PathBuf> {
    ["theme", "styles"].iter().flat_map(|place| screens(place, "css")).collect()
}

pub fn lines(path: &Path, wanted: impl Fn(&str) -> bool) -> Vec<String> {
    let text = fs::read_to_string(path).expect("글");
    text.lines().enumerate().filter(|(_, line)| wanted(line)).map(|(at, line)| format!("{}:{} {}", path.display(), at + 1, line.trim())).collect()
}
