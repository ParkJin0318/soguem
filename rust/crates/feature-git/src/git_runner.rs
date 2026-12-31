use std::fmt;
use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::regex::RegexExt;
use jskit::{Error, Result, num, text};
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning, failure_reason, sys};
use shared_base::{error_message, split_lines, t};

#[derive(Clone, Debug, Default)]
pub struct GitRunOptions {
    pub ok_codes: Option<&'static [i64]>,
    pub network: bool,
    pub timeout: Option<f64>,
    pub action: Option<String>,
    pub binary: bool,
    pub environment: Option<IndexMap<String, String>>,
}

pub fn acting(action: impl Into<String>) -> GitRunOptions {
    GitRunOptions { action: Some(action.into()), ..Default::default() }
}

const LOCAL_TIMEOUT: f64 = 60.0;
const NETWORK_TIMEOUT: f64 = 600.0;

const ENVIRONMENT: [(&str, &str); 6] = [
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_EDITOR", "true"),
    ("GIT_SEQUENCE_EDITOR", "true"),
    ("GIT_MERGE_AUTOEDIT", "no"),
    ("LC_MESSAGES", "C"),
    ("LANGUAGE", "C"),
];

const BASE_ARGS: [&str; 4] = ["-c", "core.quotepath=false", "-c", "color.ui=false"];

#[derive(Clone, Debug)]
pub struct GitError {
    pub message: String,
    pub result: Option<ProcessResult>,
}

impl GitError {
    pub fn new(message: impl Into<String>) -> Self {
        GitError { message: message.into(), result: None }
    }
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for GitError {}

pub fn git_error(message: impl Into<String>) -> Error {
    GitError::new(message).into()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DecodedOutput {
    pub text: String,
    pub lossy: bool,
    pub stderr: String,
}

pub struct GitRunner {
    runner: Rc<dyn ProcessRunning>,
}

impl GitRunner {
    pub fn new(runner: Rc<dyn ProcessRunning>) -> Self {
        GitRunner { runner }
    }

    pub fn process(&self) -> Rc<dyn ProcessRunning> {
        self.runner.clone()
    }

    pub async fn raw(&self, cwd: &str, args: &[&str], options: GitRunOptions) -> Result<ProcessResult> {
        let mut all = BASE_ARGS.to_vec();
        all.extend_from_slice(args);
        let mut environment: IndexMap<String, String> = ENVIRONMENT.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
        environment.extend(options.environment.unwrap_or_default());
        let run = ProcessRunOptions {
            current_directory: Some(cwd.to_owned()),
            environment: Some(environment),
            timeout: Some(options.timeout.unwrap_or(if options.network { NETWORK_TIMEOUT } else { LOCAL_TIMEOUT })),
            binary: options.binary.then_some(true),
        };
        self.runner.run("git", &all, run).await.map_err(|error| {
            let action = options.action.unwrap_or_else(|| t!("Couldn't run git"));
            git_error(format!("{action}: {}", error_message(error)))
        })
    }

    async fn checked(&self, cwd: &str, args: &[&str], options: GitRunOptions) -> Result<ProcessResult> {
        let ok_codes = options.ok_codes.unwrap_or(&[0]);
        let action = options.action.clone();
        let result = self.raw(cwd, args, options).await?;
        if !ok_codes.contains(&result.exit_code) {
            return Err(GitError { message: git_failure(&result, action.as_deref()), result: Some(result) }.into());
        }
        Ok(result)
    }

    pub async fn run(&self, cwd: &str, args: &[&str], options: GitRunOptions) -> Result<String> {
        Ok(self.checked(cwd, args, options).await?.stdout)
    }

    pub async fn decoded(&self, cwd: &str, args: &[&str], options: GitRunOptions) -> Result<DecodedOutput> {
        let result = self.checked(cwd, args, GitRunOptions { binary: true, ..options }).await?;
        let bytes = result.stdout_bytes.filter(|bytes| result.stdout.is_empty() && !bytes.is_empty());
        Ok(match bytes {
            None => DecodedOutput { text: result.stdout, lossy: false, stderr: result.stderr },
            Some(bytes) => {
                let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").map(<[u8]>::to_vec).unwrap_or(bytes);
                DecodedOutput { text: sys::lossy(bytes), lossy: true, stderr: result.stderr }
            }
        })
    }

    pub async fn blob(&self, cwd: &str, spec: &str) -> Option<Vec<u8>> {
        let result = self.raw(cwd, &["cat-file", "blob", spec], GitRunOptions { binary: true, ..Default::default() }).await.ok()?;
        if result.exit_code != 0 {
            return None;
        }
        Some(result.stdout_bytes.unwrap_or_else(|| result.stdout.into_bytes()))
    }

    pub async fn blob_size(&self, cwd: &str, spec: &str) -> Option<i64> {
        let output = self.optional(cwd, &["cat-file", "-s", spec]).await?;
        let size = num::parse(text::trim(&output));
        size.is_finite().then_some(size as i64)
    }

    pub async fn optional(&self, cwd: &str, args: &[&str]) -> Option<String> {
        let result = self.raw(cwd, args, GitRunOptions::default()).await.ok()?;
        (result.exit_code == 0).then_some(result.stdout)
    }
}

#[derive(Clone)]
pub struct GitAt {
    runner: Rc<GitRunner>,
    pub root: String,
}

impl GitAt {
    pub fn new(runner: Rc<GitRunner>, root: impl Into<String>) -> Self {
        GitAt { runner, root: root.into() }
    }

    pub fn process(&self) -> Rc<dyn ProcessRunning> {
        self.runner.process()
    }

    pub async fn raw(&self, args: &[&str], options: GitRunOptions) -> Result<ProcessResult> {
        self.runner.raw(&self.root, args, options).await
    }

    pub async fn run(&self, args: &[&str], options: GitRunOptions) -> Result<String> {
        self.runner.run(&self.root, args, options).await
    }

    pub async fn decoded(&self, args: &[&str], options: GitRunOptions) -> Result<DecodedOutput> {
        self.runner.decoded(&self.root, args, options).await
    }

    pub async fn blob(&self, spec: &str) -> Option<Vec<u8>> {
        self.runner.blob(&self.root, spec).await
    }

    pub async fn blob_size(&self, spec: &str) -> Option<i64> {
        self.runner.blob_size(&self.root, spec).await
    }

    pub async fn optional(&self, args: &[&str]) -> Option<String> {
        self.runner.optional(&self.root, args).await
    }
}

pub async fn with_temp_file<T>(content: &str, use_path: impl AsyncFnOnce(String) -> Result<T>) -> Result<T> {
    let only_mine = Permissions::from_mode(0o700);
    let directory = tempfile::Builder::new().prefix("soguem-git-").permissions(only_mine).tempdir_in(sys::tmpdir())?;
    let path = sys::join(&[&directory.path().to_string_lossy(), "input"]);
    sys::write_file(&path, content)?;
    use_path(path).await
}

fn known_reason(output: &str) -> Option<String> {
    macro_rules! reason {
        ($pattern:expr, $text:expr) => {
            if js!($pattern, "i").test(output) {
                return Some($text);
            }
        };
    }
    reason!(
        r"Authentication failed|could not read (Username|Password)|terminal prompts disabled|Permission denied \(publickey|Invalid username or password|HTTP Basic: Access denied",
        t!("Couldn't sign in to the remote. Check your Git credentials (Keychain or SSH key) in Terminal.")
    );
    reason!(r"\[rejected\]|non-fast-forward|\(fetch first\)|Updates were rejected", t!("The remote has commits that aren't on this branch. Pull first."));
    reason!(r"stale info|\(stale info\)", t!("The remote branch changed in the meantime. Fetch, then try again."));
    reason!(
        r"Repository not found|repository '.+' not found|does not appear to be a git repository",
        t!("Couldn't find the repository. Check the URL and your access (the signed-in account).")
    );
    reason!(
        r"Could not resolve host|unable to access|Connection (timed out|refused)|Could not read from remote repository|Network is unreachable",
        t!("Couldn't reach the remote. Check your network and the remote URL.")
    );
    reason!(
        r"would be overwritten by (checkout|merge|cherry-pick)|Please commit your changes or stash them|Please commit or stash them|Your local changes to the following files",
        t!("Your uncommitted changes would be overwritten. Commit or stash them first.")
    );
    reason!(r"untracked working tree files would be (overwritten|removed)", t!("Untracked files would be overwritten. Move or delete them, then try again."));
    reason!(
        r"Please tell me who you are|Author identity unknown|empty ident name",
        t!("There's no name or email for commits. Set git config --global user.name and user.email in Terminal.")
    );
    reason!(r"gpg failed to sign|error: gpg|signing failed", t!("Couldn't sign the commit. Check your signing settings."));
    reason!(r"index\.lock", t!("Another Git process is using this repository (index.lock). Try again when it finishes."));
    reason!(r"a branch named .* already exists", t!("A branch with that name already exists."));
    reason!(r"tag .* already exists", t!("A tag with that name already exists."));
    reason!(r"is already (checked out|used by worktree) at", t!("That branch is checked out in another worktree."));
    reason!(
        r"contains modified or untracked files|use --force to delete it",
        t!("The worktree has uncommitted changes. If you can discard them, turn on force remove and try again.")
    );
    reason!(r"is a main working tree", t!("The main worktree can't be removed."));
    reason!(
        r"cannot (move|remove) a locked working tree|is locked",
        t!("This worktree is locked. Unlock it with git worktree unlock in Terminal, then try again.")
    );
    reason!(r"'.+' already exists", t!("A folder already exists there. Choose another name."));
    reason!(r"is not a valid branch name|not a valid branch name|invalid branch name", t!("The branch name has characters that aren't allowed."));
    reason!(r"There is no tracking information|no upstream configured|has no upstream branch", t!("There's no upstream branch."));
    reason!(r"You have not concluded your merge|MERGE_HEAD exists", t!("A merge is still in progress. Resolve the conflicts or abort the merge."));
    reason!(r"not something we can merge", t!("Couldn't find the branch to merge."));
    reason!(r"refusing to merge unrelated histories", t!("The histories share no common ancestor, so they weren't merged."));
    reason!(r"nothing to commit|no changes added to commit", t!("There are no changes to commit."));
    reason!(r"patch does not apply|corrupt patch", t!("Couldn't apply the selected lines. The file may have changed in the meantime. Choose again."));
    None
}

pub fn git_failure(result: &ProcessResult, action: Option<&str>) -> String {
    let output = format!("{}\n{}", result.stderr, result.stdout);
    let reason = known_reason(&output).unwrap_or_else(|| git_error_line(result));
    match action {
        None => reason,
        Some(action) => format!("{action}: {reason}"),
    }
}

fn git_error_line(result: &ProcessResult) -> String {
    let marked = split_lines(&result.stderr, true).into_iter().map(text::trim).find_map(|line| {
        let mark = js!(r"^(fatal|error):\s*", "i").find(line).ok()??;
        Some(line[mark.end()..].to_owned())
    });
    marked.unwrap_or_else(|| failure_reason(result))
}
