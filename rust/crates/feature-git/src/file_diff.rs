use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jskit::{Result, rt, text};
use server_data::sys;
use shared_base::t;
use shared_protocol::{
    GitBinaryDiff, GitDiffArgs, GitDiffKind, GitDiffSource, GitDiffValue, GitImage, GitImageDiff, GitSubmoduleDiff, GitSubmoduleLine, GitSubmoduleTone,
};

use crate::diff::{ParsedDiff, diff_lines, is_submodule_diff, parse_diff, submodule_commits};
use crate::git_runner::{GitAt, GitRunOptions, acting, git_error};
use crate::history::parent_tree;
use crate::log::require_commit;
use crate::presentation::{DiffWarningInput, EmptyDiffInput, bytes_label, diff_warnings, empty_diff_message, size_change};
use crate::selection::{FileSelection, includes_line};
use crate::snapshot::StashEntry;
use crate::status::{StatusEntry, SubmoduleState, is_new_file};
use shared_protocol::GitFileStatus;

const DIFF_ARGS: [&str; 7] = ["diff", "--no-ext-diff", "--no-textconv", "--no-color", "--no-relative", "--src-prefix=a/", "--dst-prefix=b/"];

const IMAGE_BYTES: i64 = 10 * 1024 * 1024;
const LARGE_DIFF_CHARS: usize = 4_375_000;
const MAX_DIFF_CHARS: usize = 70_000_000;

fn image_type(path: &str) -> Option<&'static str> {
    Some(match sys::extname(path).to_lowercase().as_str() {
        ".png" => "image/png",
        ".jpg" | ".jpeg" => "image/jpeg",
        ".gif" => "image/gif",
        ".ico" => "image/x-icon",
        ".webp" => "image/webp",
        ".bmp" => "image/bmp",
        ".avif" => "image/avif",
        _ => return None,
    })
}

enum AfterSide {
    Blob(String),
    File(String),
}

#[derive(Default)]
struct DiffSides {
    before: Option<String>,
    after: Option<AfterSide>,
}

struct RenderOptions<'a> {
    force: bool,
    hide: bool,
    conflicted: bool,
    created: bool,
    renamed: bool,
    included: Option<&'a dyn Fn(i64) -> bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffBase {
    Head,
    Index,
}

pub async fn working_diff(git: &GitAt, entry: &StatusEntry, hide: bool, oid: Option<&str>, base: DiffBase) -> Result<ParsedDiff> {
    let mut args = DIFF_ARGS.to_vec();
    if hide {
        args.push("-w");
    }
    let action = acting(t!("Couldn't read the diff"));
    if is_new_file(entry.status) && !entry.submodule {
        args.extend(["--no-index", "--", "/dev/null", &entry.path]);
        let output = git.decoded(&args, GitRunOptions { ok_codes: Some(&[0, 1]), ..action }).await?;
        return Ok(parse_diff(&output.text, output.lossy, Some(&output.stderr)));
    }
    let renamed = entry.old_path.as_deref().filter(|_| entry.status == GitFileStatus::Renamed && base == DiffBase::Head);
    if renamed.is_some() {
        args.push("-M");
    }
    if oid.is_some() && base == DiffBase::Head {
        args.push("HEAD");
    } else if entry.submodule {
        args.push("--cached");
    }
    args.push("--");
    args.extend(renamed);
    args.push(&entry.path);
    let output = git.decoded(&args, action).await?;
    Ok(parse_diff(&output.text, output.lossy, Some(&output.stderr)))
}

#[derive(Clone, Debug, Default)]
pub struct WorkingDiffOptions<'a> {
    pub hide: bool,
    pub force: bool,
    pub oid: Option<&'a str>,
    pub selection: Option<&'a FileSelection>,
}

pub async fn working_file_diff(git: &GitAt, entry: &StatusEntry, options: WorkingDiffOptions<'_>) -> Result<GitDiffValue> {
    let WorkingDiffOptions { hide, force, oid, selection } = options;
    let diff = working_diff(git, entry, hide, oid, DiffBase::Head).await?;
    if entry.submodule || is_submodule_diff(&diff) {
        return Ok(submodule_diff(git, &entry.path, &diff, false, entry.submodule_state).await);
    }
    let created = is_new_file(entry.status);
    let conflicted = entry.status == GitFileStatus::Conflicted;
    let sides = DiffSides {
        before: (!created && oid.is_some()).then(|| format!("HEAD:{}", entry.old_path.as_ref().unwrap_or(&entry.path))),
        after: (entry.status != GitFileStatus::Deleted).then(|| AfterSide::File(sys::join(&[&git.root, &entry.path]))),
    };
    if let Some(special) = binary_diff(git, &entry.path, &diff, sides).await? {
        return Ok(special);
    }
    let selection = selection.filter(|_| !conflicted);
    let included = |id: i64| selection.is_some_and(|selection| includes_line(selection, &diff.version, id));
    Ok(render(
        &entry.path,
        &diff,
        RenderOptions {
            force,
            hide,
            conflicted,
            created: created || diff.header.created,
            renamed: entry.status == GitFileStatus::Renamed || diff.header.renamed,
            included: selection.is_some().then_some(&included as &dyn Fn(i64) -> bool),
        },
    ))
}

pub async fn stored_file_diff(git: &GitAt, args: &GitDiffArgs, source: &GitDiffSource, stash: Option<&StashEntry>) -> Result<GitDiffValue> {
    let hide = args.hide_whitespace == Some(true);
    let action = || acting(t!("Couldn't read the diff"));
    let old_path = args.old_path.as_deref();
    let mut paths = vec!["--", &args.path];
    paths.extend(old_path);
    let earlier = old_path.unwrap_or(&args.path);
    let (output, before, after) = match source {
        GitDiffSource::Commit { sha } => {
            let mut command = vec![
                "log",
                sha,
                "-m",
                "-1",
                "--first-parent",
                "-M",
                "--patch",
                "--format=",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--src-prefix=a/",
                "--dst-prefix=b/",
            ];
            command.extend(hide.then_some("-w"));
            command.extend(paths);
            (git.decoded(&command, action()).await?, format!("{sha}^:{earlier}"), format!("{sha}:{}", args.path))
        }
        GitDiffSource::Range { from, to } => {
            let oldest = require_commit(git, from).await?;
            let before = parent_tree(git, &oldest).await?;
            let mut command = DIFF_ARGS.to_vec();
            command.push("-M");
            command.extend(hide.then_some("-w"));
            command.extend([before.as_str(), to]);
            command.extend(paths);
            (git.decoded(&command, action()).await?, format!("{before}:{earlier}"), format!("{to}:{}", args.path))
        }
        GitDiffSource::Stash | GitDiffSource::Working => {
            let Some(stash) = stash else { return Err(git_error(t!("There are no stashed changes."))) };
            let parent = format!("{}^1", stash.sha);
            let mut command = DIFF_ARGS.to_vec();
            command.extend(hide.then_some("-w"));
            command.extend([parent.as_str(), &stash.sha, "--", &args.path]);
            (git.decoded(&command, action()).await?, format!("{parent}:{}", args.path), format!("{}:{}", stash.sha, args.path))
        }
    };
    let diff = parse_diff(&output.text, output.lossy, None);
    if is_submodule_diff(&diff) {
        return Ok(submodule_diff(git, &args.path, &diff, true, None).await);
    }
    let sides = DiffSides { before: (!diff.header.created).then_some(before), after: (!diff.header.deleted).then_some(AfterSide::Blob(after)) };
    if let Some(special) = binary_diff(git, &args.path, &diff, sides).await? {
        return Ok(special);
    }
    Ok(render(
        &args.path,
        &diff,
        RenderOptions {
            force: args.force == Some(true),
            hide,
            conflicted: false,
            created: diff.header.created,
            renamed: diff.header.renamed || args.old_path.is_some(),
            included: None,
        },
    ))
}

fn value(path: &str, kind: GitDiffKind, version: &str) -> GitDiffValue {
    GitDiffValue {
        path: path.to_owned(),
        kind,
        version: version.to_owned(),
        lines: Vec::new(),
        selectable: false,
        message: None,
        warnings: None,
        truncated: None,
        image: None,
        binary: None,
        submodule: None,
    }
}

async fn binary_diff(git: &GitAt, path: &str, diff: &ParsedDiff, sides: DiffSides) -> Result<Option<GitDiffValue>> {
    if !diff.binary {
        return Ok(None);
    }
    let before = match &sides.before {
        None => None,
        Some(spec) => git.blob_size(spec).await,
    };
    let after = match &sides.after {
        None => None,
        Some(AfterSide::File(file)) => sys::stat(file).ok().map(|stats| stats.len() as i64),
        Some(AfterSide::Blob(spec)) => git.blob_size(spec).await,
    };
    let media_type = image_type(path);
    let fits = |size: Option<i64>| size.is_none_or(|size| size <= IMAGE_BYTES);
    if let Some(media_type) = media_type
        && (before.is_some() || after.is_some())
        && fits(before)
        && fits(after)
    {
        let image =
            |bytes: Vec<u8>| GitImage { src: format!("data:{media_type};base64,{}", STANDARD.encode(&bytes)), size_label: bytes_label(bytes.len() as i64) };
        let previous = match &sides.before {
            None => None,
            Some(spec) => git.blob(spec).await.map(image),
        };
        let current = match &sides.after {
            None => None,
            Some(AfterSide::File(file)) => {
                let file = file.clone();
                rt::blocking(move || sys::read_bytes(&file).ok()).await?.map(image)
            }
            Some(AfterSide::Blob(spec)) => git.blob(spec).await.map(image),
        };
        if previous.is_some() || current.is_some() {
            let change = before.zip(after).map(|(before, after)| size_change(before, after));
            let (change_label, change) = change.unzip();
            return Ok(Some(GitDiffValue {
                image: Some(GitImageDiff { before: previous, after: current, change_label, change }),
                ..value(path, GitDiffKind::Image, &diff.version)
            }));
        }
    }
    let large = media_type.is_some() && !(fits(before) && fits(after));
    let message = if large {
        t!("This image is too large to preview (over {IMAGE_BYTES}).", IMAGE_BYTES = bytes_label(IMAGE_BYTES))
    } else {
        t!("This binary file has changed.")
    };
    Ok(Some(GitDiffValue {
        message: Some(message),
        binary: Some(GitBinaryDiff {
            before_label: before.map(bytes_label),
            after_label: after.map(bytes_label),
            openable: matches!(sides.after, Some(AfterSide::File(_))) && after.is_some(),
        }),
        ..value(path, GitDiffKind::Binary, &diff.version)
    }))
}

async fn submodule_url(git: &GitAt, path: &str) -> Option<String> {
    let key = format!("submodule.{path}.url");
    let trimmed = |output: Option<String>| output.map(|output| text::trim(&output).to_owned()).filter(|url| !url.is_empty());
    match trimmed(git.optional(&["config", "--get", &key]).await) {
        Some(url) => Some(url),
        None => trimmed(git.optional(&["config", "-f", ".gitmodules", "--get", &key]).await),
    }
}

async fn submodule_diff(git: &GitAt, path: &str, diff: &ParsedDiff, read_only: bool, state: Option<SubmoduleState>) -> GitDiffValue {
    let commits = submodule_commits(diff);
    let url = submodule_url(git, path).await;
    let short = |sha: &str| text::slice(sha, 0, 7).to_owned();
    let commit = if read_only { String::new() } else { t!(" This change can be committed to the parent repository.") };
    let mut lines = Vec::new();
    if let Some(url) = &url {
        lines.push(GitSubmoduleLine {
            tone: GitSubmoduleTone::Info,
            text: t!("This is a submodule based on the {name} repository.", name = repository_name(url)),
            shas: None,
        });
    }
    match (commits.before, commits.after) {
        (Some(before), Some(after)) if before != after => lines.push(GitSubmoduleLine {
            tone: GitSubmoduleTone::Modified,
            text: t!("This submodule changed its commit from {before} to {after}.{commit}", before = short(&before), after = short(&after), commit = commit),
            shas: Some(vec![before, after]),
        }),
        (None, Some(after)) => lines.push(GitSubmoduleLine {
            tone: GitSubmoduleTone::Added,
            text: t!("This submodule was added pointing at commit {after}.{commit}", after = short(&after), commit = commit),
            shas: Some(vec![after]),
        }),
        (Some(before), None) => lines.push(GitSubmoduleLine {
            tone: GitSubmoduleTone::Removed,
            text: t!("This submodule was removed while it pointed at commit {before}.{commit}", before = short(&before), commit = commit),
            shas: Some(vec![before]),
        }),
        _ => {}
    }
    let modified = state.map_or(commits.dirty, |state| state.modified);
    let untracked = state.is_some_and(|state| state.untracked);
    if modified || untracked {
        let (what_en, what) = match (modified, untracked) {
            (true, true) => ("modified and untracked files", "고친 파일과 추적하지 않는 파일"),
            (false, true) => ("untracked files", "추적하지 않는 파일"),
            _ => ("modified files", "고친 파일"),
        };
        lines.push(GitSubmoduleLine {
            tone: GitSubmoduleTone::Changes,
            text: t!(
                "This submodule has {whatEn}. Those changes must be committed inside the submodule before they can be part of the parent repository.",
                whatEn = what_en,
                what = what
            ),
            shas: None,
        });
    }
    let absolute = sys::join(&[&git.root, path]);
    let open_path = sys::exists(&sys::join(&[&absolute, ".git"])).then_some(absolute);
    GitDiffValue { submodule: Some(GitSubmoduleDiff { url, lines, open_path }), ..value(path, GitDiffKind::Submodule, &diff.version) }
}

fn render(path: &str, diff: &ParsedDiff, options: RenderOptions<'_>) -> GitDiffValue {
    let base = |kind: GitDiffKind| value(path, kind, &diff.version);
    if diff.size > MAX_DIFF_CHARS {
        return GitDiffValue { message: Some(t!("The diff is too large to be displayed.")), ..base(GitDiffKind::Notice) };
    }
    if diff.binary {
        return GitDiffValue {
            message: Some(t!("This binary file has changed.")),
            binary: Some(GitBinaryDiff { before_label: None, after_label: None, openable: false }),
            ..base(GitDiffKind::Binary)
        };
    }
    let old_mode = diff.header.old_mode.as_deref();
    let new_mode = diff.header.new_mode.as_deref();
    if diff.hunks.is_empty() {
        let message = empty_diff_message(&EmptyDiffInput {
            created: options.created,
            renamed: options.renamed,
            old_mode,
            new_mode,
            hide_whitespace: options.hide,
            conflicted: options.conflicted,
            lossy: diff.lossy,
        });
        return GitDiffValue { message: Some(message), ..base(GitDiffKind::Notice) };
    }
    let both = old_mode.is_some() && new_mode.is_some();
    let warnings = diff_warnings(&DiffWarningInput {
        line_endings: diff.line_endings.as_ref(),
        hidden_bidi: diff.hidden_bidi,
        old_mode: old_mode.filter(|_| both),
        new_mode: new_mode.filter(|_| both),
        lossy: diff.lossy,
    });
    let warnings = (!warnings.is_empty()).then_some(warnings);
    let truncated = diff.truncated.then_some(true);
    if !options.force && (diff.size >= LARGE_DIFF_CHARS || diff.too_long) {
        return GitDiffValue {
            message: Some(t!("This diff is too large to show by default. Showing it anyway may slow things down.")),
            warnings,
            truncated,
            ..base(GitDiffKind::Large)
        };
    }
    let included = options.included.filter(|_| !diff.truncated && !diff.lossy);
    GitDiffValue { lines: diff_lines(diff, included), selectable: included.is_some(), warnings, truncated, ..base(GitDiffKind::Text) }
}

fn repository_name(url: &str) -> String {
    match js!(r"[:/]([^/:]+)\/([^/]+?)(?:\.git)?\/?$").captures(url).ok().flatten() {
        None => url.to_owned(),
        Some(found) => format!("{}/{}", &found[1], &found[2]),
    }
}
