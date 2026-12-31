use std::collections::HashSet;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use jskit::{Result, json, text};
use serde_json::json;
use shared_base::strings::error_message;
use soguem_tools::app::gateway::wiki::{WikiGitHookState, WikiHookGitReply, WikiHookReply, WikiPageHookEvent};

use super::vault::{find_vault_root, open_vault, relative_path};
use super::verify::Verifier;
use crate::file_hash::sha256_hex;
use crate::sys::{self, system_error};

const SHOW: usize = 15;
const LAYER_ORDER: [&str; 3] = ["규칙", "짜임", "원본"];
pub const GIT_HOOK_MARK: &str = "# soguem wiki: pre-commit";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookFinding {
    pub line: i64,
    pub layer: String,
    pub level: String,
    pub msg: String,
}

pub type HookReply = WikiHookReply;
pub type PageHookEvent = WikiPageHookEvent;
pub type GitHookResult = WikiHookGitReply;

fn context(text: &str) -> String {
    let reply = json!({ "hookSpecificOutput": { "hookEventName": "PostToolUse", "additionalContext": text } });
    format!("{}\n", json::stringify(&reply))
}

fn count<'a>(found: impl IntoIterator<Item = &'a HookFinding>, level: &str) -> usize {
    found.into_iter().filter(|finding| finding.level == level).count()
}

fn report(name: &str, found: &[HookFinding], fresh: &[&HookFinding]) -> String {
    let old = found.len() - fresh.len();
    let errors = count(fresh.iter().copied(), "error");
    let mut out = format!("{name} verify: 새 결과 error {errors}·warn {}", count(fresh.iter().copied(), "warn"));
    if old > 0 {
        out += &format!(", 앞서 알린 {old}건(error {})은 그대로 남았다", count(found, "error") - errors);
    }
    for finding in fresh.iter().take(SHOW) {
        let line = text::pad_start(&finding.line.to_string(), 4, ' ');
        out += &format!("\n  {line}  {} {}  {}", text::pad_end(&finding.level, 5, ' '), finding.layer, finding.msg);
    }
    if fresh.len() > SHOW {
        out += &format!("\n  외 {}건은 soguem wiki verify 로 본다", fresh.len() - SHOW);
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageHookOptions {
    pub state_dir: Option<String>,
    pub today: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageHookNote {
    pub text: String,
    pub blocking: bool,
}

pub fn page_hook(event: &PageHookEvent, options: &PageHookOptions) -> Result<HookReply> {
    Ok(match page_hook_note(event, options)? {
        None => HookReply { code: 0, stdout: None, stderr: None },
        Some(note) if note.blocking => HookReply { code: 2, stdout: None, stderr: Some(format!("{}\n", note.text)) },
        Some(note) => HookReply { code: 0, stdout: Some(context(&note.text)), stderr: None },
    })
}

fn layer_order(layer: &str) -> usize {
    LAYER_ORDER.iter().position(|known| *known == layer).unwrap_or(9)
}

pub fn page_hook_note(event: &PageHookEvent, options: &PageHookOptions) -> Result<Option<PageHookNote>> {
    let given = event.tool_input.as_ref().and_then(|input| input.file_path.as_deref()).unwrap_or_default();
    if given.is_empty() || !sys::exists(given) {
        return Ok(None);
    }
    let path = sys::real_path(&sys::resolve(&[given]))?;
    let Some(root) = find_vault_root(&sys::dirname(&path)) else { return Ok(None) };
    let Ok(vault) = open_vault(Some(&root), &root) else { return Ok(None) };
    let verifier = Verifier::new(&vault, options.today.as_deref());
    if !verifier.is_page(&path) {
        return Ok(None);
    }
    let name = relative_path(&vault, &path);
    let mut found: Vec<HookFinding> = match verifier.findings(std::slice::from_ref(&path)) {
        Ok(found) => found.into_iter().map(|f| HookFinding { line: f.line, layer: f.layer, level: f.level, msg: f.msg }).collect(),
        Err(error) => return Ok(Some(PageHookNote { text: format!("{name} verify: {}", error_message(&error)), blocking: false })),
    };
    found.sort_by_key(|finding| (layer_order(&finding.layer), finding.line));
    let owner = format!("{}|{}|{path}", event.session_id.as_deref().unwrap_or_default(), event.agent_id.as_deref().unwrap_or_default());
    let state_dir = options.state_dir.clone().unwrap_or_else(|| sys::join(&[&sys::tmpdir(), "soguem-wiki-hook"]));
    let state = sys::join(&[&state_dir, &format!("{}.json", &sha256_hex(&owner)[..16])]);
    let kept = sys::read_text(&state).ok().and_then(|text| serde_json::from_str::<Vec<String>>(&text).ok());
    let seen: HashSet<String> = kept.unwrap_or_default().into_iter().collect();
    let keys: Vec<String> = found.iter().map(|f| format!("{}|{}|{}", f.layer, f.level, f.msg)).collect();
    let fresh: Vec<&HookFinding> = found.iter().zip(&keys).filter(|(_, key)| !seen.contains(*key)).map(|(finding, _)| finding).collect();
    sys::mkdir_all(&state_dir)?;
    sys::write_file(&state, json::stringify(&keys))?;
    if keys.iter().collect::<HashSet<_>>() == seen.iter().collect::<HashSet<_>>() {
        return Ok(None);
    }
    let text = if found.is_empty() { format!("{name} verify: 앞서 알린 것이 모두 풀렸다") } else { report(&name, &found, &fresh) };
    Ok(Some(PageHookNote { text, blocking: fresh.iter().any(|finding| finding.level == "error") }))
}

fn git(cwd: &str, args: &[&str]) -> Option<String> {
    let result = Command::new("git").args(["-C", cwd]).args(args).output().ok()?;
    result.status.success().then(|| text::trim(&sys::lossy(result.stdout)).to_owned())
}

pub fn git_hook_script() -> String {
    [
        "#!/bin/sh",
        GIT_HOOK_MARK,
        "# 커밋 전에 vault 규칙 검사(soguem wiki check)를 돈다. 위반이 있으면 커밋을 멈춘다.",
        "# knowledge 팩의 SessionStart 훅(soguem wiki hook git)이 깔고 고친다. 손으로 고쳐 쓰려면 둘째 줄을 지운다.",
        r#"cd "$(git rev-parse --show-toplevel)" || exit 1"#,
        r#"CLI="${SOGUEM_CLI_BIN:-$HOME/.local/bin/soguem}""#,
        r#"if [ ! -x "$CLI" ]; then"#,
        r#"  echo "pre-commit: soguem CLI 가 없어 wiki check 를 건너뛴다" >&2"#,
        "  exit 0",
        "fi",
        r#"if ! "$CLI" wiki check -q; then"#,
        r#"  echo "pre-commit: soguem wiki check 위반을 고친 뒤 다시 커밋한다" >&2"#,
        "  exit 1",
        "fi",
        "",
    ]
    .join("\n")
}

fn write_hook(path: &str, script: &str) -> Result<()> {
    sys::write_file(path, script)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).map_err(|error| system_error(&error, "chmod", &format!("'{path}'")).into())
}

pub fn ensure_git_hook(start: &str) -> Result<GitHookResult> {
    let bare = |state| GitHookResult { state, path: None, note: None };
    let at = |state, path: &str| GitHookResult { state, path: Some(path.to_owned()), note: None };
    let foreign = |path: &str, note: String| GitHookResult { state: WikiGitHookState::Foreign, path: Some(path.to_owned()), note: Some(note) };
    let Some(root) = find_vault_root(start) else { return Ok(bare(WikiGitHookState::NotVault)) };
    let Some(top) = git(&root, &["rev-parse", "--show-toplevel"]) else { return Ok(bare(WikiGitHookState::NotGit)) };
    if let Some(hooks) = git(&root, &["config", "--get", "core.hooksPath"]).filter(|hooks| !hooks.is_empty()) {
        let configured = if sys::is_absolute(&hooks) { hooks } else { sys::join(&[&top, &hooks]) };
        if sys::exists(&configured) && !sys::read_dir(&configured)?.is_empty() {
            let note = format!("core.hooksPath 가 {configured} 를 가리켜 커밋 훅을 깔지 않았다");
            return Ok(foreign(&configured, note));
        }
        git(&root, &["config", "--unset", "core.hooksPath"]);
    }
    let common = git(&root, &["rev-parse", "--git-common-dir"]).unwrap_or_default();
    let common = if sys::is_absolute(&common) { common } else { sys::join(&[&root, &common]) };
    let path = sys::join(&[&common, "hooks", "pre-commit"]);
    let script = git_hook_script();
    if sys::exists(&path) {
        let current = sys::read_text(&path)?;
        if current == script {
            return Ok(at(WikiGitHookState::Current, &path));
        }
        if !current.contains(GIT_HOOK_MARK) {
            return Ok(foreign(&path, format!("{path} 가 이미 있어(사람이 깐 훅) 건드리지 않았다")));
        }
        write_hook(&path, &script)?;
        return Ok(at(WikiGitHookState::Updated, &path));
    }
    sys::mkdir_all(&sys::dirname(&path))?;
    write_hook(&path, &script)?;
    Ok(at(WikiGitHookState::Installed, &path))
}
