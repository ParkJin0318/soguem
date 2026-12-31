#![allow(dead_code)]

use std::rc::Rc;
use std::sync::{Mutex, MutexGuard};

use soguem_tools::core::command::{CommandDef, Ctx, parse_argv};
use soguem_tools::core::globals::global_aliases;
use soguem_tools::core::io::{MemoryIO, MemoryIOInput, memory_io};
use soguem_tools::core::output::{OutputOptions, default_output};
use soguem_tools::registry::all_namespaces;
use soguem_tools::run::run;

static ENV: Mutex<()> = Mutex::new(());

const KEYS: [&str; 2] = ["SOGUEM_CLI_CACHE_DIR", "SOGUEM_CLI_CA_AUTO"];

pub fn args(argv: &[&str]) -> Vec<String> {
    argv.iter().map(|&arg| arg.to_owned()).collect()
}

pub fn words(line: &str) -> Vec<String> {
    line.split(' ').map(str::to_owned).collect()
}

pub struct EnvPatch {
    saved: Vec<(String, Option<std::ffi::OsString>)>,
    _held: Option<MutexGuard<'static, ()>>,
}

fn set_env(name: &str, value: Option<&std::ffi::OsStr>) {
    match value {
        Some(value) => unsafe { std::env::set_var(name, value) },
        None => unsafe { std::env::remove_var(name) },
    }
}

fn patched(patch: &[(&str, Option<&str>)], held: Option<MutexGuard<'static, ()>>) -> EnvPatch {
    let saved = patch.iter().map(|(name, _)| ((*name).to_owned(), std::env::var_os(name))).collect();
    for (name, value) in patch {
        set_env(name, value.map(std::ffi::OsStr::new));
    }
    EnvPatch { saved, _held: held }
}

impl Drop for EnvPatch {
    fn drop(&mut self) {
        for (name, value) in &self.saved {
            set_env(name, value.as_deref());
        }
    }
}

pub fn env_lock() -> MutexGuard<'static, ()> {
    ENV.lock().unwrap_or_else(|held| held.into_inner())
}

pub fn with_env(patch: &[(&str, Option<&str>)]) -> EnvPatch {
    patched(patch, Some(env_lock()))
}

pub fn patch_env(patch: &[(&str, Option<&str>)]) -> EnvPatch {
    patched(patch, None)
}

pub struct Sandbox {
    pub cache_dir: String,
    _env: EnvPatch,
    _root: tempfile::TempDir,
}

pub fn sandbox() -> Sandbox {
    let held = env_lock();
    let root = tempfile::Builder::new().prefix("soguem-cli-").tempdir().unwrap();
    let cache_dir = root.path().canonicalize().unwrap().join("cache").to_string_lossy().into_owned();
    let env = patched(&[(KEYS[0], Some(&cache_dir)), (KEYS[1], Some("0"))], Some(held));
    Sandbox { cache_dir, _env: env, _root: root }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

pub async fn run_cli(argv: &[&str], input: MemoryIOInput) -> Outcome {
    let io = memory_io(input);
    let code = run(&args(argv), io.clone()).await;
    let written = io.written();
    Outcome { code, stdout: written.stdout, stderr: written.stderr }
}

pub fn stdin(text: &str) -> MemoryIOInput {
    MemoryIOInput { stdin: Some(text.to_owned()), ..MemoryIOInput::default() }
}

pub struct TestCtx {
    pub ctx: Ctx,
    pub io: Rc<MemoryIO>,
}

pub fn test_ctx(argv: &[&str], input: MemoryIOInput) -> TestCtx {
    let bound = parse_argv(&args(argv), &global_aliases(), None);
    let io = memory_io(input);
    let confirm = bound.flags.bool("confirm").unwrap();
    let dry_run = bound.flags.bool("dry-run").unwrap();
    let ctx = Ctx {
        positional: bound.positional,
        flags: bound.flags,
        out: OutputOptions { io: io.clone(), ..default_output() },
        confirm,
        dry_run,
        io: io.clone(),
        exit_code: Default::default(),
    };
    TestCtx { ctx, io }
}

pub fn command_path(cmd: &CommandDef) -> Vec<String> {
    for ns in all_namespaces() {
        if ns.commands.iter().any(|entry| entry.name == cmd.name && entry.usage == cmd.usage) {
            return if ns.name.is_empty() { vec![cmd.name.clone()] } else { vec![ns.name, cmd.name.clone()] };
        }
    }
    panic!("레지스트리에 없는 커맨드: {}", cmd.name);
}

fn shell_words(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if let Some(open) = quote {
            if ch == open {
                quote = None;
            } else if ch == '\\' && open == '"' && i + 1 < chars.len() {
                i += 1;
                word.push(chars[i]);
            } else {
                word.push(ch);
            }
        } else if ch == '\'' || ch == '"' {
            quote = Some(ch);
            started = true;
        } else if ch == '\\' && i + 1 < chars.len() {
            i += 1;
            word.push(chars[i]);
            started = true;
        } else if ch.is_whitespace() {
            if started {
                words.push(std::mem::take(&mut word));
            }
            started = false;
        } else {
            word.push(ch);
            started = true;
        }
        i += 1;
    }
    if started {
        words.push(word);
    }
    words
}

pub fn soguem_argv(line: &str) -> Option<Vec<String>> {
    let words = shell_words(line);
    let start = words.iter().position(|word| word == "soguem")?;
    let ends = |word: &String| ["|", "||", "&&", ";", ">", ">>", "<", "2>&1"].contains(&word.as_str()) || word.starts_with("<<");
    Some(words[start + 1..].iter().take_while(|word| !ends(word)).cloned().collect())
}
