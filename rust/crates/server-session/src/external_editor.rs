use std::cell::RefCell;
use std::os::unix::fs::DirBuilderExt;
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::rt::{self, Timer};
use jskit::{Result, bail, text};
use server_data::sys::{basename, join, read_text, remove, tmpdir, write_file};
use server_data::{ProcessRunOptions, ProcessRunning};
use shared_base::{new_id, shell_quote, split_on_whitespace, t};

use crate::directory_watch::watch_directory;
use crate::local_commands::OpenTerminal;

const WATCH_LIMIT_MS: u64 = 30 * 60 * 1000;
const SETTLE_MS: u64 = 150;

fn gui_wait_flag(program: &str) -> Option<&'static str> {
    match program {
        "code" | "code-insiders" | "cursor" | "windsurf" | "mate" => Some("-w"),
        "subl" | "zed" => Some("--wait"),
        _ => None,
    }
}

pub type ResolveEditor = Rc<dyn Fn(&str) -> Option<String>>;

#[derive(Clone)]
pub struct ExternalEditorTools {
    pub runner: Rc<dyn ProcessRunning>,
    pub environment: IndexMap<String, String>,
    pub resolve: ResolveEditor,
    pub open_terminal: OpenTerminal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorChoice {
    pub command: String,
    pub gui: bool,
}

pub fn choose_editor(environment: &IndexMap<String, String>, resolve: impl Fn(&str) -> Option<String>) -> Option<EditorChoice> {
    let named = ["VISUAL", "EDITOR"].iter().filter_map(|name| environment.get(*name)).map(|value| text::trim(value)).find(|value| !value.is_empty());
    if let Some(value) = named {
        let flag = split_on_whitespace(value).first().and_then(|program| gui_wait_flag(&basename(program)));
        let command = match flag {
            Some(flag) if !value.contains(flag) => format!("{value} {flag}"),
            _ => value.to_owned(),
        };
        return Some(EditorChoice { command, gui: flag.is_some() });
    }
    ["code", "vi", "nano"].iter().find_map(|name| {
        let path = shell_quote(&resolve(name)?);
        let flag = gui_wait_flag(name);
        Some(EditorChoice { command: flag.map_or_else(|| path.clone(), |flag| format!("{path} {flag}")), gui: flag.is_some() })
    })
}

fn prompt_folder() -> Result<String> {
    let folder = join(&[&tmpdir(), &format!("soguem-prompt-{}", new_id())]);
    std::fs::DirBuilder::new().mode(0o700).create(&folder)?;
    Ok(folder)
}

fn edited(file: &str) -> Option<String> {
    let text = read_text(file).ok()?;
    Some(text.strip_suffix('\n').map(str::to_owned).unwrap_or(text))
}

pub async fn edit_externally(text: &str, tools: &ExternalEditorTools, on_text: impl Fn(&str) + 'static) -> Result<()> {
    let Some(editor) = choose_editor(&tools.environment, |name| (tools.resolve)(name)) else {
        bail!("{}", t!("Couldn't find an editor. Set $EDITOR or install code, vi or nano."));
    };
    let directory = prompt_folder()?;
    let file = join(&[&directory, "prompt.md"]);
    write_file(&file, text)?;
    if editor.gui {
        let options = ProcessRunOptions { environment: Some(tools.environment.clone()), timeout: Some(WATCH_LIMIT_MS as f64 / 1000.0), ..Default::default() };
        let closed = tools.runner.run("/bin/sh", &["-c", &format!("{} \"$0\"", editor.command), &file], options).await;
        let text = closed.map(|_| edited(&file));
        remove(&directory)?;
        if let Some(text) = text? {
            on_text(&text);
        }
        return Ok(());
    }
    let last = Rc::new(RefCell::new(text.to_owned()));
    let on_text = Rc::new(on_text);
    let timer: RefCell<Option<Timer>> = RefCell::new(None);
    let watched = file.clone();
    let watcher = watch_directory(&directory, move |_| {
        let (last, on_text, file) = (last.clone(), on_text.clone(), watched.clone());
        let settled = rt::set_timeout(SETTLE_MS, move || {
            if let Some(text) = edited(&file).filter(|text| *text != *last.borrow()) {
                last.replace(text.clone());
                on_text(&text);
            }
        });
        if let Some(earlier) = timer.replace(Some(settled)) {
            earlier.clear();
        }
    })?;
    rt::set_timeout(WATCH_LIMIT_MS, move || {
        drop(watcher);
        let _ = remove(&directory);
    });
    (tools.open_terminal)(&format!("{} {}", editor.command, shell_quote(&file))).await
}
