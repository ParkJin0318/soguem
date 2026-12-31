use std::fs::File;
use std::io::Write;
use std::rc::Rc;

use agent_drivers::{AgentCliContext, AgentDefinition, AgentExtras, AgentFile, AgentInspectTopic, AgentPluginAction, AgentRoots, Env};
use indexmap::IndexMap;
use jskit::rt::LocalFuture;
use jskit::{Result, bail, err, json, text, time};
use percent_encoding::percent_decode_str;
use serde_json::Value;
use server_data::sys::{dirname, exists, is_absolute, is_directory, join, mkdir_all, read_text, resolve, system_error, write_file};
use server_data::{ProcessRunOptions, ProcessRunning};
use shared_base::{t, tc};
use shared_session::{
    ConversationContent, ConversationExportInput, LocalTokenUsage, McpAction, Notice, NoticeKind, PlanUsage, SessionPanel, SessionPanelName,
    SessionPanelResult, SessionPanelRow, conversation_markdown, export_file_name, mcp_action_label, mcp_sign_in_label, mcp_status_label,
};
use soguem_tools::encode_uri_component;

use crate::live_session::LiveSession;
use crate::live_session_controller::McpReach;
use crate::settings_files::{PermissionBehavior, RuleOperation, edit_permission_rule};

const PLUGIN_TIMEOUT: f64 = 60.0;

pub type ReadPlanUsage = Rc<dyn Fn() -> LocalFuture<Result<Option<PlanUsage>>>>;
pub type ReadLocalUsage = Rc<dyn Fn() -> Option<Result<LocalTokenUsage>>>;

#[derive(Clone)]
pub struct PanelContext {
    pub session: Rc<LiveSession>,
    pub definition: Rc<dyn AgentDefinition>,
    pub home: String,
    pub executable: String,
    pub environment: IndexMap<String, String>,
    pub runner: Rc<dyn ProcessRunning>,
    pub plan_usage: Option<ReadPlanUsage>,
    pub local_usage: Option<ReadLocalUsage>,
}

impl PanelContext {
    fn roots(&self) -> AgentRoots {
        AgentRoots { home: self.home.clone(), cwd: self.session.launch_target.directory.clone() }
    }

    fn cli(&self) -> AgentCliContext {
        AgentCliContext { executable: self.executable.clone(), env: Env::clone(&self.environment), cwd: self.session.cwd() }
    }

    fn shown(&self, path: &str) -> String {
        match path.strip_prefix(&self.home) {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
            _ => path.to_owned(),
        }
    }

    fn settings_file(&self, index: &str) -> Option<AgentFile> {
        self.definition.places().settings_files(&self.roots()).into_iter().nth(index.parse().ok()?)
    }

    fn info(&self, text: String) {
        self.session.add_notice(Notice { kind: NoticeKind::Info, text });
    }
}

struct PermissionRule {
    behavior: PermissionBehavior,
    rule: String,
}

fn behavior_label(behavior: PermissionBehavior) -> String {
    match behavior {
        PermissionBehavior::Allow => t!("Allow"),
        PermissionBehavior::Ask => t!("Ask"),
        PermissionBehavior::Deny => t!("Deny"),
    }
}

fn on_off(enabled: bool) -> String {
    if enabled { t!("On") } else { t!("Off") }
}

fn row(id: impl Into<String>, title: impl Into<String>, detail: impl Into<Option<String>>) -> SessionPanelRow {
    SessionPanelRow { id: id.into(), title: title.into(), detail: detail.into(), trailing: None, enabled: true }
}

fn marked(row: SessionPanelRow, trailing: impl Into<Option<String>>) -> SessionPanelRow {
    SessionPanelRow { trailing: trailing.into(), ..row }
}

fn panel(title: String, rows: Vec<SessionPanelRow>, empty: String) -> SessionPanel {
    SessionPanel { title, note: None, rows, empty }
}

fn noted(note: String, panel: SessionPanel) -> SessionPanel {
    SessionPanel { note: Some(note), ..panel }
}

fn decoded(id: &str, prefix: &str) -> Option<String> {
    let text = id.strip_prefix(prefix)?;
    let escaped = text.split('%').skip(1).all(|rest| rest.len() >= 2 && rest.as_bytes()[..2].iter().all(u8::is_ascii_hexdigit));
    escaped.then(|| percent_decode_str(text).decode_utf8().ok().map(Into::into)).flatten()
}

fn numbered<T>(items: Vec<T>, id: &str, prefix: &str) -> Option<T> {
    items.into_iter().nth(id.strip_prefix(prefix)?.parse().ok()?)
}

fn create_file(path: &str, content: &str) -> Result<()> {
    if exists(path) {
        return Ok(());
    }
    mkdir_all(&dirname(path))?;
    let mut file = File::create_new(path).map_err(|error| system_error(&error, "open", &format!("'{path}'")))?;
    file.write_all(content.as_bytes())?;
    Ok(())
}

pub async fn session_panel(context: &PanelContext, name: SessionPanelName, row: Option<&str>, argument: Option<&str>) -> Result<SessionPanel> {
    match name {
        SessionPanelName::Help => Ok(help_panel(context)),
        SessionPanelName::Memory => Ok(memory_panel(context)),
        SessionPanelName::Permissions => match (row, rule_argument(argument)) {
            (Some(row), _) => Ok(permission_rule_panel(context, row)),
            (None, Some(adding)) => Ok(permission_adding_panel(context, &adding)),
            (None, None) => with_inspected(context, AgentInspectTopic::Permissions, permissions_panel(context)).await,
        },
        SessionPanelName::Mcp => match row {
            Some(row) => mcp_server_panel(context, row).await,
            None => mcp_panel(context).await,
        },
        SessionPanelName::Export => Ok(export_panel(context)),
        SessionPanelName::Plugins => match row {
            Some(row) => plugin_item_panel(context, row).await,
            None => plugins_panel(context, argument).await,
        },
        SessionPanelName::Skills => Ok(skills_panel(context)),
        SessionPanelName::Hooks => with_inspected(context, AgentInspectTopic::Hooks, hooks_panel(context)).await,
        SessionPanelName::Agents => agents_panel(context).await,
        SessionPanelName::Sandbox => Ok(sandbox_panel(context)),
        SessionPanelName::ReleaseNotes => release_notes_panel(context).await,
        SessionPanelName::Cd => Ok(cd_panel(context, argument)),
    }
}

async fn with_inspected(context: &PanelContext, topic: AgentInspectTopic, mut panel: SessionPanel) -> Result<SessionPanel> {
    let sections = context.session.controller.inspect(topic).await?;
    let seen = sections.into_iter().flat_map(|section| section.rows).enumerate().map(|(index, inspected)| SessionPanelRow {
        id: format!("seen:agent:{index}"),
        title: inspected.title,
        detail: inspected.detail,
        trailing: inspected.trailing,
        enabled: false,
    });
    panel.rows.extend(seen);
    Ok(panel)
}

fn help_panel(context: &PanelContext) -> SessionPanel {
    let commands = context.session.head().commands;
    let rows = commands.iter().map(|command| {
        let hint = if command.argument_hint.is_empty() { String::new() } else { format!(" {}", command.argument_hint) };
        let description = Some(command.description.clone()).filter(|description| !description.is_empty());
        row(format!("cmd:{}", command.name), format!("/{}{hint}", command.name), description)
    });
    noted(
        t!("Start with ! for a shell command, and use @ to mention a file. Messages you send during a turn are queued and go out after it."),
        panel(t!("Commands · ⏎ puts it in the input"), rows.collect(), t!("No commands.")),
    )
}

fn memory_panel(context: &PanelContext) -> SessionPanel {
    let files = context.definition.places().instruction_files(&context.roots());
    let rows = files.iter().enumerate().map(|(index, file)| {
        let missing = (!exists(&file.path)).then(|| t!("Missing · choose to create"));
        marked(row(format!("file:{index}"), &file.label, context.shown(&file.path)), missing)
    });
    noted(
        t!("Files the agent reads when it opens a session. Your edits apply from the next session."),
        panel(t!("Instruction files · ⏎ opens"), rows.collect(), t!("This agent's instruction file locations are unknown.")),
    )
}

fn permission_rules(file: &AgentFile) -> Vec<PermissionRule> {
    let settings = read_text(&file.path).ok().and_then(|text| json::parse(&text)).unwrap_or_default();
    let listed = |behavior: PermissionBehavior| {
        let rules = settings.pointer(&format!("/permissions/{behavior}")).and_then(Value::as_array).into_iter().flatten();
        rules.filter_map(Value::as_str).map(move |rule| PermissionRule { behavior, rule: rule.to_owned() }).collect::<Vec<_>>()
    };
    [PermissionBehavior::Allow, PermissionBehavior::Ask, PermissionBehavior::Deny].into_iter().flat_map(listed).collect()
}

fn rule_id(action: &str, file_index: usize, rule: &PermissionRule) -> String {
    format!("{action}:{file_index}:{}:{}", rule.behavior, encode_uri_component(&rule.rule))
}

fn parse_rule_id(id: &str) -> Option<(&str, &str, PermissionRule)> {
    let mut fields = id.splitn(4, ':');
    let (action, file_index, behavior, rule) = (fields.next()?, fields.next()?, fields.next()?, fields.next()?);
    let rule = PermissionRule { behavior: PermissionBehavior::parse(behavior)?, rule: decoded(rule, "")? };
    matches!(action, "rule" | "add" | "remove").then_some((action, file_index, rule))
}

fn rule_argument(argument: Option<&str>) -> Option<PermissionRule> {
    let (behavior, rule) = text::trim(argument?).split_once(text::is_space)?;
    let behavior = PermissionBehavior::parse(&behavior.to_ascii_lowercase())?;
    let rule = text::trim(rule).to_owned();
    (!rule.is_empty() && !rule.contains(['\n', '\r', '\u{2028}', '\u{2029}'])).then_some(PermissionRule { behavior, rule })
}

fn permission_adding_panel(context: &PanelContext, adding: &PermissionRule) -> SessionPanel {
    let label = behavior_label(adding.behavior);
    let files = context.definition.places().settings_files(&context.roots());
    let rows = files.iter().enumerate().map(|(index, file)| {
        let title = t!("Add to {label} settings · {behavior} · {rule}", label = &file.label, behavior = &label, rule = &adding.rule);
        row(rule_id("add", index, adding), title, context.shown(&file.path))
    });
    noted(
        t!("Choose the settings file to add it to."),
        panel(
            t!("Add permission rule · {behavior} · {rule}", behavior = &label, rule = &adding.rule),
            rows.collect(),
            t!("This agent's settings file locations are unknown."),
        ),
    )
}

fn permissions_panel(context: &PanelContext) -> SessionPanel {
    let files = context.definition.places().settings_files(&context.roots());
    let rules = files.iter().enumerate().flat_map(|(index, file)| {
        let shown = move |rule: PermissionRule| {
            let title = format!("{} · {}", behavior_label(rule.behavior), rule.rule);
            marked(row(rule_id("rule", index, &rule), title, None), file.label.clone())
        };
        permission_rules(file).into_iter().map(shown)
    });
    let opens = files
        .iter()
        .enumerate()
        .map(|(index, file)| row(format!("open:{index}"), t!("Open {label} settings file", label = &file.label), context.shown(&file.path)));
    noted(
        t!("Rules from the settings files. Add one directly with `/permissions allow|ask|deny <rule>`."),
        panel(
            t!("Permission rules · ⏎ to choose what to do with a rule"),
            rules.chain(opens).collect(),
            t!("This agent's settings file locations are unknown."),
        ),
    )
}

fn permission_rule_panel(context: &PanelContext, id: &str) -> SessionPanel {
    let found = parse_rule_id(id).and_then(|(_, index, rule)| Some((index.parse::<usize>().ok()?, rule, context.settings_file(index)?)));
    let Some((index, rule, file)) = found else {
        return panel(t!("Permission rule"), Vec::new(), t!("Couldn't find that rule."));
    };
    let rows = vec![
        row(rule_id("remove", index, &rule), t!("Delete this rule"), t!("Removes it from the {label} settings file", label = &file.label)),
        row(format!("open:{index}"), t!("Open settings file"), context.shown(&file.path)),
    ];
    panel(format!("{} · {}", behavior_label(rule.behavior), rule.rule), rows, String::new())
}

fn export_panel(context: &PanelContext) -> SessionPanel {
    let snapshot = context.session.controller.snapshot();
    let has_conversation = snapshot.items.iter().any(|item| matches!(item.content, ConversationContent::User { .. }));
    if !has_conversation {
        return panel(t!("Export conversation"), Vec::new(), t!("No conversation to export."));
    }
    let file = export_file_name(&context.session.title(), time::now_ms());
    let rows = vec![
        row("copy", t!("Copy Markdown to clipboard"), t!("Copies your messages, replies and one line per tool as Markdown")),
        row("save", t!("Save to file"), format!("~/Downloads/{file}")),
    ];
    noted(
        t!("You can also save straight to a file with `/export <path>`."),
        panel(t!("Export conversation · ⏎ to choose"), rows, t!("No conversation to export.")),
    )
}

async fn mcp_panel(context: &PanelContext) -> Result<SessionPanel> {
    let servers = context.session.controller.mcp_servers().await;
    let empty = if servers.is_some() { t!("No MCP servers attached.") } else { t!("This agent reports MCP server status after the first turn.") };
    let rows = servers.into_iter().flatten().map(|server| {
        let id = format!("server:{}", encode_uri_component(&server.name));
        marked(row(id, server.name, server.detail), mcp_status_label(&server.status))
    });
    Ok(panel(t!("MCP servers · ⏎ to choose what to do with a server"), rows.collect(), empty))
}

async fn mcp_server_panel(context: &PanelContext, id: &str) -> Result<SessionPanel> {
    let controller = &context.session.controller;
    let server = match decoded(id, "server:") {
        Some(name) => controller.mcp_servers().await.into_iter().flatten().find(|server| server.name == name),
        None => None,
    };
    let Some(server) = server else { return Ok(panel(t!("MCP server"), Vec::new(), t!("Couldn't find that server."))) };
    let (off, encoded) = (server.status == "disabled", encode_uri_component(&server.name));
    let sign_in = (server.status == "needs-auth" && controller.mcp_can_sign_in())
        .then(|| row(format!("signin:{encoded}"), mcp_sign_in_label(), t!("Signs in in your browser · attaches to this session when done")));
    let actions = McpAction::ALL.iter().filter(|action| off == (**action == McpAction::Enable)).filter_map(|action| {
        let detail = match controller.mcp_reach(*action, &server.name) {
            McpReach::None => return None,
            McpReach::Live => t!("Applies to this session now"),
            McpReach::NextSession => t!("Applies from the next session"),
        };
        Some(row(format!("act:{action}:{encoded}"), mcp_action_label(*action), detail))
    });
    let rows = sign_in.into_iter().chain(actions).collect();
    Ok(panel(format!("{} · {}", server.name, mcp_status_label(&server.status)), rows, t!("Nothing to do with this server.")))
}

async fn plugins_panel(context: &PanelContext, argument: Option<&str>) -> Result<SessionPanel> {
    let Some(extras) = context.definition.extras() else {
        return Ok(panel(t!("Plugins"), Vec::new(), t!("This agent doesn't provide a plugin list.")));
    };
    let plugins = extras.list_plugins(&context.cli()).await?;
    let wanted = text::trim(argument.unwrap_or_default());
    let install = (!wanted.is_empty()).then(|| {
        let title = t!("Install plugin · {trimmed}", trimmed = wanted);
        row(format!("install:{}", encode_uri_component(wanted)), title, t!("Installs with the CLI · applies from the next session"))
    });
    let installed = plugins.into_iter().map(|plugin| {
        let meta: Vec<String> = [plugin.version, plugin.source, plugin.description].into_iter().flatten().filter(|part| !part.is_empty()).collect();
        let detail = Some(meta.join(" · ")).filter(|meta| !meta.is_empty());
        marked(row(format!("plugin:{}", encode_uri_component(&plugin.name)), plugin.name, detail), on_off(plugin.enabled))
    });
    Ok(noted(
        t!("You can also install directly with `/plugin <name>`. Changes apply after `/reload-plugins` or from the next session."),
        panel(t!("Plugins · ⏎ to manage"), install.into_iter().chain(installed).collect(), t!("No plugins installed.")),
    ))
}

async fn plugin_item_panel(context: &PanelContext, id: &str) -> Result<SessionPanel> {
    let plugin = match (context.definition.extras(), decoded(id, "plugin:")) {
        (Some(extras), Some(name)) => extras.list_plugins(&context.cli()).await?.into_iter().find(|plugin| plugin.name == name),
        _ => None,
    };
    let Some(plugin) = plugin else { return Ok(panel(t!("Plugins"), Vec::new(), t!("Couldn't find that plugin."))) };
    let encoded = encode_uri_component(&plugin.name);
    let (toggle, title) = if plugin.enabled { (AgentPluginAction::Disable, t!("Turn off plugin")) } else { (AgentPluginAction::Enable, t!("Turn on plugin")) };
    let mut rows = vec![
        row(format!("act:{toggle}:{encoded}"), title, t!("Applies from the next session or after `/reload-plugins`")),
        row(format!("act:uninstall:{encoded}"), t!("Delete plugin"), t!("Removes the plugin from this device")),
    ];
    rows.extend(
        plugin
            .path
            .filter(|path| exists(path))
            .map(|path| row(format!("open:{}", encode_uri_component(&path)), t!("Open install folder"), context.shown(&path))),
    );
    Ok(panel(format!("{} · {}", plugin.name, on_off(plugin.enabled)), rows, String::new()))
}

fn skills_panel(context: &PanelContext) -> SessionPanel {
    let Some(extras) = context.definition.extras() else {
        return panel(t!("Skills"), Vec::new(), t!("This agent's skill locations are unknown."));
    };
    let rows = extras.list_skills(&context.roots()).into_iter().enumerate().map(|(index, skill)| {
        let detail = skill.description.unwrap_or_else(|| context.shown(&skill.path));
        marked(row(format!("skill:{index}"), skill.name, detail), skill.source)
    });
    panel(t!("Skills · ⏎ opens SKILL.md"), rows.collect(), t!("No skills installed."))
}

fn hooks_panel(context: &PanelContext) -> SessionPanel {
    let Some(extras) = context.definition.extras() else {
        return panel(t!("Hooks"), Vec::new(), t!("This agent's hook settings location is unknown."));
    };
    let rows = extras.list_hooks(&context.roots()).into_iter().enumerate().map(|(index, hook)| {
        let matcher = hook.matcher.map(|matcher| format!(" ({matcher})")).unwrap_or_default();
        marked(row(format!("hook:{index}"), format!("{}{matcher}", hook.event), hook.command), hook.source)
    });
    noted(t!("Hooks attached to the agent lifecycle."), panel(t!("Hooks · ⏎ opens the settings file"), rows.collect(), t!("No hooks registered.")))
}

async fn agents_panel(context: &PanelContext) -> Result<SessionPanel> {
    let Some(extras) = context.definition.extras() else {
        return Ok(panel(t!("Subagents"), Vec::new(), t!("Couldn't read this agent's subagent list.")));
    };
    let agents = extras.list_agents(&context.cli(), &context.roots()).await?;
    let rows = agents.into_iter().enumerate().map(|(index, agent)| {
        let detail = agent.description.or_else(|| agent.path.map(|path| context.shown(&path)));
        marked(row(format!("agent:{index}"), agent.name, detail), agent.source)
    });
    Ok(panel(t!("Subagents · ⏎ opens or puts it in the input"), rows.collect(), t!("No subagents defined.")))
}

fn sandbox_panel(context: &PanelContext) -> SessionPanel {
    let Some(extras) = context.definition.extras() else {
        return panel(t!("Sandbox"), Vec::new(), t!("This agent doesn't support sandbox settings."));
    };
    let state = extras.sandbox_state(&context.roots());
    let path = context.shown(&state.path);
    let choices = state.choices.into_iter().map(|choice| {
        let current = (choice.value == state.mode).then(|| t!("Current"));
        marked(row(format!("mode:{}", choice.value), choice.label, choice.detail), current)
    });
    let rows = choices.chain([row("open", t!("Open settings file"), path.clone())]).collect();
    noted(t!("Settings file: {path} · a new mode applies from the next session.", path = path), panel(t!("Sandbox · ⏎ changes the mode"), rows, String::new()))
}

async fn release_notes_panel(context: &PanelContext) -> Result<SessionPanel> {
    let Some(extras) = context.definition.extras() else {
        return Ok(panel(t!("Release notes"), Vec::new(), t!("Couldn't read the release notes.")));
    };
    let notes = extras.release_notes(&context.cli(), &context.roots()).await?;
    let title = match notes.version {
        Some(version) => t!("Release notes · {version} · ⏎ to copy", version = version),
        None => t!("Release notes · ⏎ to copy"),
    };
    let rows = notes.lines.into_iter().enumerate().map(|(index, line)| marked(row(format!("note:{index}"), line.text, None), line.version));
    Ok(panel(title, rows.collect(), t!("No release notes.")))
}

fn resolve_directory(raw: &str, home: &str, cwd: &str) -> String {
    let expanded = match raw.strip_prefix('~') {
        Some("") => home.to_owned(),
        Some(rest) if rest.starts_with('/') => join(&[home, &rest[1..]]),
        _ => raw.to_owned(),
    };
    if is_absolute(&expanded) { resolve(&[&expanded]) } else { resolve(&[cwd, &expanded]) }
}

fn cd_panel(context: &PanelContext, argument: Option<&str>) -> SessionPanel {
    let raw = text::trim(argument.unwrap_or_default());
    let cwd = context.session.cwd();
    if raw.is_empty() {
        let note = t!("Current folder: ") + &context.shown(&cwd);
        return noted(note, panel(t!("Change working folder"), Vec::new(), t!("Add the path to move to · `/cd <path>`")));
    }
    let target = resolve_directory(raw, &context.home, &cwd);
    let shown = context.shown(&target);
    if !is_directory(&target) {
        return panel(t!("Change working folder"), Vec::new(), t!("Couldn't find the folder · {target}", target = shown));
    }
    let title = t!("Change working folder · {target}", target = &shown);
    let rows =
        vec![row(format!("cd:{}", encode_uri_component(&target)), t!("Trust and move to this folder"), shown), row("cancel", tc!("git", "Cancel"), None)];
    noted(t!("A session is tied to its folder, so this moves to a new session that takes over the conversation so far."), panel(title, rows, String::new()))
}

pub async fn session_panel_action(context: &PanelContext, name: SessionPanelName, id: &str) -> Result<SessionPanelResult> {
    match name {
        SessionPanelName::Help => Ok(match id.strip_prefix("cmd:") {
            Some(command) => SessionPanelResult::Insert { text: format!("/{command} ") },
            None => SessionPanelResult::Done,
        }),
        SessionPanelName::Memory => {
            let file = numbered(context.definition.places().instruction_files(&context.roots()), id, "file:");
            let file = file.ok_or_else(|| err!("{}", t!("Couldn't find that file.")))?;
            create_file(&file.path, "")?;
            Ok(SessionPanelResult::OpenPath { path: file.path })
        }
        SessionPanelName::Permissions => permissions_action(context, id),
        SessionPanelName::Export => export_action(context, id),
        SessionPanelName::Mcp => mcp_action(context, id).await,
        SessionPanelName::Plugins => plugins_action(context, id).await,
        SessionPanelName::Skills => {
            let skills = context.definition.extras().map(|extras| extras.list_skills(&context.roots())).unwrap_or_default();
            let skill = numbered(skills, id, "skill:").ok_or_else(|| err!("{}", t!("Couldn't find that skill.")))?;
            Ok(SessionPanelResult::OpenPath { path: skill.path })
        }
        SessionPanelName::Hooks => {
            let hooks = context.definition.extras().map(|extras| extras.list_hooks(&context.roots())).unwrap_or_default();
            let hook = numbered(hooks, id, "hook:").ok_or_else(|| err!("{}", t!("Couldn't find that hook.")))?;
            Ok(SessionPanelResult::OpenPath { path: hook.path })
        }
        SessionPanelName::Agents => {
            let agents = match context.definition.extras() {
                Some(extras) => extras.list_agents(&context.cli(), &context.roots()).await?,
                None => Vec::new(),
            };
            let agent = numbered(agents, id, "agent:").ok_or_else(|| err!("{}", t!("Couldn't find that subagent.")))?;
            Ok(match agent.path.filter(|path| exists(path)) {
                Some(path) => SessionPanelResult::OpenPath { path },
                None => SessionPanelResult::Insert { text: format!("@{} ", agent.name) },
            })
        }
        SessionPanelName::Sandbox => sandbox_action(context, id),
        SessionPanelName::ReleaseNotes => {
            let line = release_notes_panel(context).await?.rows.into_iter().find(|line| line.id == id);
            Ok(line.map_or(SessionPanelResult::Done, |line| {
                let version = line.trailing.filter(|version| !version.is_empty()).map(|version| format!("[{version}] ")).unwrap_or_default();
                SessionPanelResult::Copy { text: format!("{version}{}", line.title) }
            }))
        }
        SessionPanelName::Cd => {
            if id.starts_with("cd:") {
                let target = decoded(id, "cd:").ok_or_else(|| err!("{}", t!("Couldn't find the folder to move to.")))?;
                context.session.request_change_cwd(&target);
            }
            Ok(SessionPanelResult::Done)
        }
    }
}

fn permissions_action(context: &PanelContext, id: &str) -> Result<SessionPanelResult> {
    if let Some(index) = id.strip_prefix("open:") {
        let file = context.settings_file(index).ok_or_else(|| err!("{}", t!("Couldn't find that settings file.")))?;
        create_file(&file.path, "{}\n")?;
        return Ok(SessionPanelResult::OpenPath { path: file.path });
    }
    let found = parse_rule_id(id).and_then(|(action, index, rule)| Some((action, rule, context.settings_file(index)?)));
    let Some((action, PermissionRule { behavior, rule }, file)) = found else { bail!("{}", t!("Couldn't find that rule.")) };
    match action {
        "rule" => Ok(SessionPanelResult::Sub { row: id.to_owned() }),
        "add" => {
            let added = edit_permission_rule(&file.path, behavior, &rule, RuleOperation::Add)?;
            context.info(if added {
                t!("Added permission rule · {behavior} · {rule}", behavior = behavior_label(behavior), rule = rule)
            } else {
                t!("Permission rule already exists · {rule}", rule = rule)
            });
            Ok(SessionPanelResult::Done)
        }
        _ => {
            edit_permission_rule(&file.path, behavior, &rule, RuleOperation::Remove)?;
            context.info(t!("Deleted permission rule · {behavior} · {rule}", behavior = behavior_label(behavior), rule = rule));
            Ok(SessionPanelResult::Refresh)
        }
    }
}

fn export_action(context: &PanelContext, id: &str) -> Result<SessionPanelResult> {
    let (title, cwd, now) = (context.session.title(), context.session.cwd(), time::now_ms());
    let items = context.session.controller.snapshot().items.clone();
    let markdown = conversation_markdown(&ConversationExportInput { title: &title, cwd: Some(&cwd), exported_at: now, items: &items });
    if id == "copy" {
        context.info(t!("Copied the conversation to the clipboard as Markdown."));
        return Ok(SessionPanelResult::Copy { text: markdown });
    }
    let directory = join(&[&context.home, "Downloads"]);
    mkdir_all(&directory)?;
    let path = join(&[&directory, &export_file_name(&title, now)]);
    write_file(&path, markdown)?;
    context.info(t!("Exported the conversation · {path}", path = path));
    Ok(SessionPanelResult::Done)
}

async fn mcp_action(context: &PanelContext, id: &str) -> Result<SessionPanelResult> {
    let controller = &context.session.controller;
    let missing = || err!("{}", t!("Couldn't find that server."));
    if id.starts_with("server:") {
        return Ok(SessionPanelResult::Sub { row: id.to_owned() });
    }
    if id.starts_with("signin:") {
        let name = decoded(id, "signin:").ok_or_else(missing)?;
        let opened = controller.mcp_sign_in(&name).await?;
        let Some(url) = opened.url else { return Ok(SessionPanelResult::Refresh) };
        let after = if opened.reconnects {
            t!("It attaches to this session once you finish signing in.")
        } else {
            t!(r#"After you connect, choose "{reconnect}" in /mcp."#, reconnect = mcp_action_label(McpAction::Reconnect))
        };
        if url.get(..8).is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://")) {
            context.info(t!("MCP server {name} · Sign in in your browser. {after}", name = name, after = after));
            return Ok(SessionPanelResult::OpenUrl { url });
        }
        context.info(t!("MCP server {name} · Copied the sign-in URL to the clipboard. Paste it into your browser. {after}", name = name, after = after));
        return Ok(SessionPanelResult::Copy { text: url });
    }
    let act = id.strip_prefix("act:").and_then(|rest| rest.split_once(':'));
    let (action, name) = act.and_then(|(action, name)| Some((McpAction::parse(action)?, decoded(name, "")?))).ok_or_else(missing)?;
    if controller.mcp_act(action, &name, false).await? == McpReach::NextSession {
        context.info(t!("MCP server {name} · {action}. Applies from the next session.", name = name, action = mcp_action_label(action)));
    }
    Ok(SessionPanelResult::Refresh)
}

async fn plugins_action(context: &PanelContext, id: &str) -> Result<SessionPanelResult> {
    let extras = context.definition.extras().ok_or_else(|| err!("{}", t!("This agent can't manage plugins.")))?;
    if id.starts_with("plugin:") {
        return Ok(SessionPanelResult::Sub { row: id.to_owned() });
    }
    if id.starts_with("open:") {
        let path = decoded(id, "open:").ok_or_else(|| err!("{}", t!("Couldn't find that path.")))?;
        return Ok(SessionPanelResult::OpenPath { path });
    }
    if id.starts_with("install:") {
        let target = decoded(id, "install:").ok_or_else(|| err!("{}", t!("The plugin name to install is empty.")))?;
        run_plugin_command(context, extras, AgentPluginAction::Install, &target, || t!("Couldn't install the plugin.")).await?;
        context.info(t!("Installed plugin · {target}. Load it now with `/reload-plugins`.", target = target));
        return Ok(SessionPanelResult::Done);
    }
    let act = id.strip_prefix("act:").and_then(|rest| rest.split_once(':'));
    let act = act.and_then(|(action, target)| Some((AgentPluginAction::parse(action)?, decoded(target, "")?)));
    let (action, target) = act.ok_or_else(|| err!("{}", t!("Couldn't find that plugin.")))?;
    let (label, done) = match action {
        AgentPluginAction::Enable => ("켰습니다", "Turned on"),
        AgentPluginAction::Disable => ("껐습니다", "Turned off"),
        AgentPluginAction::Uninstall => ("지웠습니다", "Deleted"),
        AgentPluginAction::Install => bail!("{}", t!("Couldn't find that plugin.")),
    };
    run_plugin_command(context, extras, action, &target, || t!("The plugin command failed.")).await?;
    context.info(t!(
        "{actionDone} plugin {target}. Applies after `/reload-plugins` or from the next session.",
        actionDone = done,
        target = target,
        actionLabel = label
    ));
    Ok(SessionPanelResult::Refresh)
}

async fn run_plugin_command(
    context: &PanelContext,
    extras: &dyn AgentExtras,
    action: AgentPluginAction,
    target: &str,
    failed: impl Fn() -> String,
) -> Result<()> {
    let argv = extras.plugin_action(action, target);
    let args: Vec<&str> = argv.iter().map(String::as_str).collect();
    let options = ProcessRunOptions {
        current_directory: Some(context.session.cwd()),
        environment: Some(context.environment.clone()),
        timeout: Some(PLUGIN_TIMEOUT),
        ..Default::default()
    };
    let result = context.runner.run(&context.executable, &args, options).await?;
    if result.exit_code == 0 {
        return Ok(());
    }
    let output = if result.stderr.is_empty() { &result.stdout } else { &result.stderr };
    match text::trim(output).rsplit('\n').next() {
        Some(line) if !line.is_empty() => bail!("{line}"),
        _ => bail!("{}", failed()),
    }
}

fn sandbox_action(context: &PanelContext, id: &str) -> Result<SessionPanelResult> {
    let extras = context.definition.extras().ok_or_else(|| err!("{}", t!("This agent doesn't support sandbox settings.")))?;
    let roots = context.roots();
    let state = extras.sandbox_state(&roots);
    if id == "open" {
        create_file(&state.path, "{}\n")?;
        return Ok(SessionPanelResult::OpenPath { path: state.path });
    }
    let Some(mode) = id.strip_prefix("mode:") else { return Ok(SessionPanelResult::Done) };
    let choice = state.choices.iter().find(|choice| choice.value == mode).ok_or_else(|| err!("{}", t!("Unknown sandbox mode.")))?;
    extras.set_sandbox_mode(&roots, mode)?;
    context.info(t!(r#"Changed the sandbox to "{label}" · applies from the next session."#, label = &choice.label));
    Ok(SessionPanelResult::Refresh)
}
