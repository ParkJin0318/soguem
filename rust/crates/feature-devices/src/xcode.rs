use std::cmp::Ordering;
use std::process::{Command, Stdio};

use indexmap::IndexMap;
use jskit::intl::Collator;
use jskit::regex::{RegexExt, js};
use server_data::{ProcessRunOptions, ProcessRunning, is_executable_file, succeeded, sys};

pub type XcodeEnvironment = IndexMap<String, String>;

fn application_roots() -> Vec<String> {
    vec!["/Applications".to_owned(), sys::join(&[&sys::homedir(), "Applications"])]
}

fn by_preference(collator: &Collator, left: &str, right: &str) -> Ordering {
    match (left == "Xcode.app", right == "Xcode.app") {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        _ => collator.compare(right, left),
    }
}

pub fn xcode_developer_dirs(roots: Option<&[String]>) -> Vec<String> {
    let roots = roots.map_or_else(application_roots, <[String]>::to_vec);
    let (app, collator) = (js(r"^Xcode.*\.app$", ""), Collator::new(None, true));
    let mut dirs = Vec::new();
    for root in &roots {
        let Ok(mut names) = sys::read_dir(root) else { continue };
        names.retain(|name| app.test(name));
        names.sort_by(|left, right| by_preference(&collator, left, right));
        for name in &names {
            let dir = sys::join(&[root, name, "Contents", "Developer"]);
            if is_executable_file(&sys::join(&[&dir, "usr", "bin", "simctl"])) {
                dirs.push(dir);
            }
        }
    }
    dirs
}

pub async fn find_xcode(runner: &dyn ProcessRunning, dirs: Option<&dyn Fn() -> Vec<String>>) -> Option<XcodeEnvironment> {
    let options = ProcessRunOptions { timeout: Some(15.0), ..Default::default() };
    if runner.run("xcrun", &["--find", "simctl"], options).await.is_ok_and(|selected| succeeded(&selected)) {
        return Some(IndexMap::new());
    }
    let dir = dirs.map_or_else(|| xcode_developer_dirs(None), |dirs| dirs()).into_iter().next()?;
    Some(IndexMap::from([("DEVELOPER_DIR".to_owned(), dir)]))
}

pub fn has_xcode_simulator() -> bool {
    let selected = Command::new("xcrun")
        .args(["--find", "simctl"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    selected || !xcode_developer_dirs(None).is_empty()
}
