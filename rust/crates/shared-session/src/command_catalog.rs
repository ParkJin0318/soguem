use jskit::num;
use jskit::text::is_space;
use serde::{Deserialize, Serialize};
use shared_base::{character_count, t, trim_whitespaces, trim_whitespaces_and_newlines};

use crate::SessionPanelName;
use crate::command_card::SessionCardName;
use crate::conversation_model::LiveSessionStatus;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandEntry {
    pub name: String,
    pub description: String,
    pub argument_hint: String,
    pub is_built_in: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aliases: Option<Vec<String>>,
}

impl CommandEntry {
    fn aliases(&self) -> &[String] {
        self.aliases.as_deref().unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandMatch {
    pub entry: CommandEntry,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnknownCommand {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closest: Option<String>,
}

jskit::string_enum! {
    pub enum CommandSettingsPage { Sessions = "sessions", General = "general" }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum NativeCommand {
    ModelPicker,
    SetModel {
        model: String,
    },
    EffortPicker,
    SetEffort {
        level: String,
    },
    ModePicker,
    Plan {
        prompt: String,
    },
    Clear,
    Resume {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        query: Option<String>,
    },
    Rename {
        title: String,
    },
    Close,
    Shell {
        command: String,
    },
    Diff,
    Tasks,
    Vim,
    Keybindings {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
    },
    Copy {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        back: Option<i64>,
    },
    Fork,
    Rewind,
    SideQuestion {
        question: String,
    },
    Export {
        path: String,
    },
    Card {
        card: SessionCardName,
        command: String,
    },
    Fast {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on: Option<bool>,
    },
    CompactConfirm,
    AddDir {
        path: String,
    },
    ReloadPlugins,
    Doctor,
    Option {
        category: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
    },
    Settings {
        page: CommandSettingsPage,
    },
    Unavailable {
        name: String,
    },
    Panel {
        panel: SessionPanelName,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        argument: Option<String>,
    },
}

struct BuiltIn {
    name: &'static str,
    description: fn() -> String,
    hint: fn() -> String,
    aliases: &'static [&'static str],
}

const fn built_in(name: &'static str, description: fn() -> String, hint: fn() -> String, aliases: &'static [&'static str]) -> BuiltIn {
    BuiltIn { name, description, hint, aliases }
}

const BUILT_INS: &[BuiltIn] = &[
    built_in("btw", || t!("Ask a side question without disturbing the conversation"), || t!("[question]"), &["side"]),
    built_in("rewind", || t!("Rewind the conversation and code to an earlier point"), String::new, &["undo", "checkpoint"]),
    built_in("fork", || t!("Branch the conversation into a new session"), String::new, &["branch"]),
    built_in("mcp", || t!("View and manage MCP servers"), String::new, &[]),
    built_in("plugin", || t!("View plugins and turn them on or off"), || t!("[name]"), &["plugins"]),
    built_in("model", || t!("Change the model"), || t!("[model]"), &[]),
    built_in("effort", || t!("Set the effort level"), || t!("[level]"), &[]),
    built_in("fast", || t!("Turn fast mode on or off"), || "[on|off]".to_owned(), &[]),
    built_in("plan", || t!("Enter plan mode"), || t!("[request]"), &[]),
    built_in("permissions", || t!("Change the permission mode"), String::new, &["allowed-tools"]),
    built_in("skills", || t!("View available skills"), String::new, &[]),
    built_in("output-style", || t!("Choose this session's output style"), || t!("[style]"), &[]),
    built_in("rename", || t!("Rename the session"), || t!("<title>"), &["name"]),
    built_in("export", || t!("Export the conversation to a Markdown file"), || t!("[path]"), &[]),
    built_in("add-dir", || t!("Add a working folder"), || t!("[path]"), &[]),
    built_in("cd", || t!("Change the working folder"), || t!("[path]"), &[]),
    built_in("diff", || t!("Open or close the changes review panel"), String::new, &[]),
    built_in("tasks", || t!("View background tasks and the timeline"), String::new, &["bashes"]),
    built_in("status", || t!("View the session's model, environment and account"), String::new, &[]),
    built_in("usage", || t!("View plan limits and usage"), String::new, &["cost"]),
    built_in("stats", || t!("View daily activity and usage stats"), String::new, &[]),
    built_in("context", || t!("View context usage"), String::new, &[]),
    built_in("memory", || t!("Open the instruction files the agent reads"), String::new, &[]),
    built_in("config", || t!("Open session settings"), String::new, &["settings"]),
    built_in("sandbox", || t!("View and change sandbox mode"), String::new, &[]),
    built_in("theme", || t!("Open appearance settings"), String::new, &[]),
    built_in("resume", || t!("Find a past session and resume it"), || t!("[search]"), &["continue"]),
    built_in("help", || t!("View the list of commands"), String::new, &[]),
    built_in("copy", || t!("Copy the last reply to the clipboard"), || "[N]".to_owned(), &[]),
    built_in("clear", || t!("Clear the conversation and start over"), String::new, &["reset", "new"]),
    built_in("compact", || t!("Summarize the conversation to free up context"), || t!("[instructions]"), &[]),
    built_in("hooks", || t!("View active hooks"), String::new, &[]),
    built_in("agents", || t!("View the list of agents"), String::new, &[]),
    built_in("release-notes", || t!("View the agent's release notes"), String::new, &[]),
    built_in("reload-plugins", || t!("Reload plugins and settings"), String::new, &[]),
    built_in("doctor", || t!("Diagnose the agent in a terminal"), String::new, &[]),
    built_in("vim", || t!("Turn vim mode on or off in the input field"), String::new, &[]),
    built_in("keybindings", || t!("Open the keyboard shortcuts file"), String::new, &[]),
    built_in("exit", || t!("Close the session"), String::new, &["quit"]),
];

const ALWAYS_HIDDEN: &[&str] = &[
    "login",
    "logout",
    "ide",
    "terminal-setup",
    "statusline",
    "tui",
    "scroll-speed",
    "install",
    "upgrade",
    "setup-bedrock",
    "setup-vertex",
    "mobile",
    "desktop",
    "remote-env",
    "remote-control",
    "teleport",
    "web-setup",
    "install-github-app",
    "privacy-settings",
    "chrome",
    "restart",
    "daemon",
];

fn is_built_in(name: &str) -> bool {
    BUILT_INS.iter().any(|spec| spec.name == name || spec.aliases.contains(&name))
}

fn scattered(query: &str, name: &str) -> bool {
    let mut wanted = query.chars().peekable();
    for c in name.chars() {
        wanted.next_if_eq(&c);
        if wanted.peek().is_none() {
            return true;
        }
    }
    false
}

fn rank(query: &str, entry: &CommandEntry) -> Option<(u8, Option<String>)> {
    let name = entry.name.to_lowercase();
    let alias = |matches: &dyn Fn(&str) -> bool| entry.aliases().iter().find(|alias| matches(alias)).cloned();
    if query.is_empty() || name == query {
        return Some((0, None));
    }
    if let Some(exact) = alias(&|alias| alias == query) {
        return Some((1, Some(exact)));
    }
    if name.starts_with(query) {
        return Some((2, None));
    }
    if let Some(prefixed) = alias(&|alias| alias.starts_with(query)) {
        return Some((3, Some(prefixed)));
    }
    if name.rsplit_once(':').is_some_and(|(_, tail)| tail.starts_with(query)) {
        return Some((4, None));
    }
    let length = character_count(query);
    if length >= 2 {
        if name.contains(query) {
            return Some((5, None));
        }
        if let Some(middle) = alias(&|alias| alias.contains(query)) {
            return Some((5, Some(middle)));
        }
    }
    let description_minimum = if query.is_ascii() { 3 } else { 2 };
    if length >= description_minimum && entry.description.to_lowercase().contains(query) {
        return Some((6, None));
    }
    (length >= 3 && query.is_ascii() && scattered(query, &name)).then_some((7, None))
}

fn edit_distance(lhs: &str, rhs: &str) -> usize {
    let rhs: Vec<u16> = rhs.encode_utf16().collect();
    let mut previous: Vec<usize> = (0..=rhs.len()).collect();
    for (row, unit) in lhs.encode_utf16().enumerate() {
        let mut diagonal = previous[0];
        previous[0] = row + 1;
        for (column, other) in rhs.iter().enumerate() {
            let above = previous[column + 1];
            previous[column + 1] = (above + 1).min(previous[column] + 1).min(diagonal + usize::from(unit != *other));
            diagonal = above;
        }
    }
    previous[rhs.len()]
}

fn given(argument: &str) -> Option<String> {
    (!argument.is_empty()).then(|| argument.to_owned())
}

fn panel(panel: SessionPanelName, argument: &str) -> NativeCommand {
    NativeCommand::Panel { panel, argument: given(argument) }
}

fn native_with_argument(name: &str, argument: &str) -> Option<NativeCommand> {
    let text = argument.to_owned();
    Some(match name {
        "model" => NativeCommand::SetModel { model: text },
        "effort" => NativeCommand::SetEffort { level: text },
        "resume" | "continue" => NativeCommand::Resume { query: Some(text) },
        "rename" | "name" => NativeCommand::Rename { title: text },
        "copy" => {
            let back = num::parse(argument);
            if back.fract() != 0.0 || !back.is_finite() || back < 1.0 {
                return None;
            }
            NativeCommand::Copy { text: None, back: Some(back as i64) }
        }
        "fast" => match text.to_lowercase().as_str() {
            "on" | "true" => NativeCommand::Fast { on: Some(true) },
            "off" | "false" => NativeCommand::Fast { on: Some(false) },
            _ => return None,
        },
        "export" => NativeCommand::Export { path: text },
        "permissions" => panel(SessionPanelName::Permissions, argument),
        _ => return None,
    })
}

fn native_alone(name: &str) -> Option<NativeCommand> {
    let card = |card: SessionCardName| NativeCommand::Card { card, command: format!("/{name}") };
    Some(match name {
        "model" => NativeCommand::ModelPicker,
        "effort" => NativeCommand::EffortPicker,
        "resume" | "continue" => NativeCommand::Resume { query: None },
        "copy" => NativeCommand::Copy { text: None, back: None },
        "context" => card(SessionCardName::Context),
        "usage" | "cost" => card(SessionCardName::Usage),
        "status" => card(SessionCardName::Status),
        "stats" => card(SessionCardName::Stats),
        "fast" => NativeCommand::Fast { on: None },
        "export" => panel(SessionPanelName::Export, ""),
        "compact" => NativeCommand::CompactConfirm,
        "reload-plugins" => NativeCommand::ReloadPlugins,
        "doctor" => NativeCommand::Doctor,
        "config" | "settings" => NativeCommand::Settings { page: CommandSettingsPage::Sessions },
        "skills" => panel(SessionPanelName::Skills, ""),
        "hooks" => panel(SessionPanelName::Hooks, ""),
        "agents" => panel(SessionPanelName::Agents, ""),
        "sandbox" => panel(SessionPanelName::Sandbox, ""),
        "release-notes" => panel(SessionPanelName::ReleaseNotes, ""),
        "permissions" => NativeCommand::ModePicker,
        "memory" => panel(SessionPanelName::Memory, ""),
        "mcp" => panel(SessionPanelName::Mcp, ""),
        "help" => panel(SessionPanelName::Help, ""),
        _ => return None,
    })
}

fn native_either_way(name: &str, argument: &str) -> Option<NativeCommand> {
    Some(match name {
        "plan" => NativeCommand::Plan { prompt: argument.to_owned() },
        "clear" | "new" | "reset" => NativeCommand::Clear,
        "exit" | "quit" => NativeCommand::Close,
        "diff" => NativeCommand::Diff,
        "tasks" | "bashes" => NativeCommand::Tasks,
        "vim" => NativeCommand::Vim,
        "keybindings" => NativeCommand::Keybindings { path: None },
        "fork" | "branch" => NativeCommand::Fork,
        "rewind" | "undo" | "checkpoint" => NativeCommand::Rewind,
        "btw" | "side" => NativeCommand::SideQuestion { question: argument.to_owned() },
        "add-dir" => NativeCommand::AddDir { path: argument.to_owned() },
        "output-style" => NativeCommand::Option { category: "output_style".to_owned(), value: given(argument) },
        "theme" => NativeCommand::Settings { page: CommandSettingsPage::General },
        "plugin" | "plugins" => panel(SessionPanelName::Plugins, argument),
        "cd" => panel(SessionPanelName::Cd, argument),
        "allowed-tools" => panel(SessionPanelName::Permissions, argument),
        _ => return None,
    })
}

pub struct CommandCatalog;

impl CommandCatalog {
    pub fn entries(status: &LiveSessionStatus) -> Vec<CommandEntry> {
        let built_ins = BUILT_INS.iter().map(|spec| CommandEntry {
            name: spec.name.to_owned(),
            description: (spec.description)(),
            argument_hint: (spec.hint)(),
            is_built_in: true,
            aliases: (!spec.aliases.is_empty()).then(|| spec.aliases.iter().map(|alias| (*alias).to_owned()).collect()),
        });
        let listed = status.commands.iter().filter(|command| !is_built_in(&command.name) && !ALWAYS_HIDDEN.contains(&command.name.as_str())).map(|command| {
            CommandEntry {
                name: command.name.clone(),
                description: command.description.clone(),
                argument_hint: command.hint.clone().unwrap_or_default(),
                is_built_in: false,
                aliases: None,
            }
        });
        built_ins.chain(listed).collect()
    }

    pub fn completions(draft: &str, candidates: &[CommandEntry]) -> Vec<CommandMatch> {
        let Some(query) = draft.strip_prefix('/').filter(|query| !query.contains([' ', '\n'])) else { return Vec::new() };
        let query = query.to_lowercase();
        let mut ranked: Vec<(u8, CommandMatch)> = candidates
            .iter()
            .filter_map(|entry| {
                let (rank, alias) = rank(&query, entry)?;
                Some((rank, CommandMatch { entry: entry.clone(), alias }))
            })
            .collect();
        ranked.sort_by_key(|(rank, _)| *rank);
        ranked.into_iter().map(|(_, found)| found).collect()
    }

    pub fn command_name(text: &str) -> Option<String> {
        let body = trim_whitespaces_and_newlines(text).strip_prefix('/')?;
        let end = body.find(|c: char| !(c.is_ascii_alphanumeric() || "_:.-".contains(c))).unwrap_or(body.len());
        let (name, rest) = body.split_at(end);
        (name.starts_with(|c: char| c.is_ascii_alphabetic()) && (rest.is_empty() || rest.starts_with(is_space))).then(|| name.to_owned())
    }

    pub fn unknown(text: &str, candidates: &[CommandEntry]) -> Option<UnknownCommand> {
        let name = Self::command_name(text)?;
        if candidates.iter().all(|entry| entry.is_built_in) {
            return None;
        }
        let lowered = name.to_lowercase();
        let known = candidates.iter().any(|entry| entry.name.to_lowercase() == lowered || entry.aliases().contains(&lowered));
        if known || ALWAYS_HIDDEN.contains(&lowered.as_str()) || Self::native(text).is_some() {
            return None;
        }
        let closest = candidates
            .iter()
            .map(|entry| (edit_distance(&lowered, &entry.name.to_lowercase()), entry))
            .filter(|(distance, _)| (1..=2).contains(distance))
            .min_by_key(|(distance, _)| *distance);
        Some(UnknownCommand { name, closest: closest.map(|(_, entry)| entry.name.clone()) })
    }

    pub fn native(text: &str) -> Option<NativeCommand> {
        let trimmed = trim_whitespaces_and_newlines(text);
        if let Some(command) = trimmed.strip_prefix('!') {
            return Some(NativeCommand::Shell { command: trim_whitespaces_and_newlines(command).to_owned() });
        }
        let body = trimmed.strip_prefix('/').filter(|body| !body.contains('\n'))?.trim_start_matches(' ');
        if body.is_empty() {
            return None;
        }
        let (name, argument) = body.split_once(' ').unwrap_or((body, ""));
        let argument = trim_whitespaces(argument);
        if ALWAYS_HIDDEN.contains(&name) {
            return Some(NativeCommand::Unavailable { name: name.to_owned() });
        }
        native_either_way(name, argument).or_else(|| if argument.is_empty() { native_alone(name) } else { native_with_argument(name, argument) })
    }
}
