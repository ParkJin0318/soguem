use std::io::Write;

use jskit::rt;
use jskit::{Result, text};
use server_data::{ProcessRunOptions, ProcessRunning, git_output, sys};

const LOCKFILES: &[&str] = &["package-lock.json", "bun.lock", "bun.lockb", "yarn.lock", "pnpm-lock.yaml"];
const NEVER_COPIED: &[&str] = &[".claude/settings.local.json"];
const MAX_FILES: usize = 2_000;
const TIMEOUT: f64 = 120.0;
const COPY_TIMEOUT: f64 = 300.0;
const CHECK_BATCH: usize = 200;
const WORKTREE_FOLDER: &str = "/.claude/worktrees/";

async fn git(runner: &dyn ProcessRunning, directory: &str, args: &[&str]) -> Option<String> {
    git_output(runner, directory, args, Some(TIMEOUT)).await
}

fn entries(output: Option<String>, separator: char) -> Vec<String> {
    output.unwrap_or_default().split(separator).filter(|entry| !entry.is_empty()).map(str::to_owned).collect()
}

fn copy_into(repo_root: &str, worktree: &str, relative: &str) {
    let (source, target) = (sys::join(&[repo_root, relative]), sys::join(&[worktree, relative]));
    if sys::exists(&target) || !sys::is_file(&source) || sys::mkdir_all(&sys::dirname(&target)).is_err() {
        return;
    }
    let _ = sys::copy_file(&source, &target);
}

async fn clone_tree(runner: &dyn ProcessRunning, source: &str, target: &str) {
    let options = ProcessRunOptions { timeout: Some(COPY_TIMEOUT), ..Default::default() };
    let _ = runner.run("cp", &["-c", "-R", source, target], options).await;
}

async fn included_files(runner: &dyn ProcessRunning, repo_root: &str) -> Vec<String> {
    if !sys::exists(&sys::join(&[repo_root, ".worktreeinclude"])) {
        return Vec::new();
    }
    let listed = git(runner, repo_root, &["ls-files", "--others", "--ignored", "--exclude-from=.worktreeinclude", "-z"]).await;
    let mut matched = entries(listed, '\0');
    matched.truncate(MAX_FILES);
    let mut ignored = Vec::new();
    for batch in matched.chunks(CHECK_BATCH) {
        let mut args = vec!["-c", "core.quotepath=false", "check-ignore", "--"];
        args.extend(batch.iter().map(String::as_str));
        ignored.extend(entries(git(runner, repo_root, &args).await, '\n'));
    }
    ignored
}

async fn clone_into(runner: &dyn ProcessRunning, repo_root: &str, worktree: &str, relative: &str) {
    let target = sys::join(&[worktree, relative]);
    if !sys::exists(&target) && sys::mkdir_all(&sys::dirname(&target)).is_ok() {
        clone_tree(runner, &sys::join(&[repo_root, relative]), &target).await;
    }
}

async fn claude_local_entries(runner: &dyn ProcessRunning, repo_root: &str) -> Result<Vec<String>> {
    let folder = sys::join(&[repo_root, ".claude"]);
    if !sys::exists(&folder) {
        return Ok(Vec::new());
    }
    let args = ["ls-files", "--others", "--ignored", "--exclude-standard", "--directory", "-z", "--", ".claude"];
    let mut expanded = Vec::new();
    for path in entries(git(runner, repo_root, &args).await, '\0') {
        if path != ".claude/" {
            expanded.push(path);
            continue;
        }
        for name in sys::read_dir(&folder)? {
            let directory = sys::lstat(&sys::join(&[&folder, &name])).is_ok_and(|entry| entry.is_dir());
            expanded.push(format!(".claude/{name}{}", if directory { "/" } else { "" }));
        }
    }
    expanded.retain(|path| !path.starts_with(".claude/worktrees/") && !NEVER_COPIED.contains(&path.as_str()));
    Ok(expanded)
}

async fn seed_node_modules(runner: &dyn ProcessRunning, repo_root: &str, worktree: &str) {
    let (source, target) = (sys::join(&[repo_root, "node_modules"]), sys::join(&[worktree, "node_modules"]));
    if !sys::exists(&source) || sys::exists(&target) {
        return;
    }
    let read = |root: &str, name: &str| sys::read_bytes(&sys::join(&[root, name])).ok();
    let same = LOCKFILES.iter().any(|name| read(worktree, name).is_some_and(|ours| read(repo_root, name).as_ref() == Some(&ours)));
    if same {
        clone_tree(runner, &source, &target).await;
    }
}

pub async fn seed_worktree(runner: &dyn ProcessRunning, repo_root: &str, worktree: &str) -> Result<()> {
    for path in claude_local_entries(runner, repo_root).await? {
        match path.strip_suffix('/') {
            Some(folder) => clone_into(runner, repo_root, worktree, folder).await,
            None => copy_into(repo_root, worktree, &path),
        }
    }
    let included = included_files(runner, repo_root).await;
    let (from, to) = (repo_root.to_owned(), worktree.to_owned());
    rt::blocking(move || {
        included.iter().filter(|path| !NEVER_COPIED.contains(&path.as_str())).for_each(|path| copy_into(&from, &to, path));
    })
    .await?;
    seed_node_modules(runner, repo_root, worktree).await;
    Ok(())
}

pub async fn exclude_worktree_folder(runner: &dyn ProcessRunning, repo_root: &str, pattern: Option<&str>) {
    let common = git(runner, repo_root, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).await.unwrap_or_default();
    let common = text::trim(&common);
    if !common.is_empty() {
        let _ = add_pattern(&sys::join(&[common, "info", "exclude"]), pattern.unwrap_or(WORKTREE_FOLDER));
    }
}

fn add_pattern(path: &str, pattern: &str) -> Result<()> {
    let current = if sys::exists(path) { sys::read_text(path)? } else { String::new() };
    if current.split('\n').any(|line| text::trim(line) == pattern) {
        return Ok(());
    }
    sys::mkdir_all(&sys::dirname(path))?;
    let gap = if current.is_empty() || current.ends_with('\n') { "" } else { "\n" };
    std::fs::OpenOptions::new().append(true).create(true).open(path)?.write_all(format!("{gap}{pattern}\n").as_bytes())?;
    Ok(())
}
