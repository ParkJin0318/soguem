use std::rc::Rc;

use jskit::re;
use jskit::regex::RegexExt;
use jskit::time::now_ms;
use shared_protocol::{SessionHead, SessionSetPermissionModeArgs, intents};
use shared_session::{
    AgentCapabilities, Choice, LiveSessionStatus, StatusWarning, auto_compact_warning, effort_choices, mcp_warning, mode_choices, rate_limit_warning,
};
use ui_base::prelude::*;
use ui_kit::icons::{AtSign, FolderPlus, ListChecks, Paperclip, Slash};
use ui_kit::{Chip, Role, Spinner};

use crate::composer_panels::{BarMenuContent, BarMenuGroup, BarMenuItem, RowAction};
use crate::composer_state::ComposerMenuKind;
use crate::use_session::use_session_intent;
use crate::vim::VimState;

#[derive(Clone, Copy, PartialEq)]
pub struct BarMenuActions {
    pub pick_files: Callback<()>,
    pub insert_trigger: Callback<&'static str>,
    pub set_permission_mode: Callback<String>,
    pub set_model: Callback<String>,
    pub set_effort: Callback<String>,
    pub set_option: Callback<(String, String)>,
    pub open_rules: Callback<()>,
    pub add_directory: Callback<()>,
}

fn plain_item(id: &str, title: String, icon: Element, on_select: impl Fn() + 'static) -> BarMenuItem {
    BarMenuItem { id: id.to_owned(), title, subtitle: None, checked: false, icon: Some(icon), on_select: RowAction::new(on_select) }
}

fn choice_items(choices: Vec<Choice>, current: Option<&str>, select: Callback<String>) -> Vec<BarMenuItem> {
    let item = |choice: Choice| BarMenuItem {
        id: choice.value.clone(),
        title: choice.label,
        subtitle: choice.detail,
        checked: Some(choice.value.as_str()) == current,
        icon: None,
        on_select: RowAction::new(move || select.call(choice.value.clone())),
    };
    choices.into_iter().map(item).collect()
}

fn only_note(header: String, note: String) -> BarMenuContent {
    BarMenuContent { header: Some(header), note: Some(note), ..BarMenuContent::default() }
}

pub fn bar_menu_content(kind: ComposerMenuKind, head: &SessionHead, actions: BarMenuActions) -> BarMenuContent {
    let status = &head.status;
    match kind {
        ComposerMenuKind::Attach => BarMenuContent {
            items: vec![
                plain_item("files", t!("Add files or photos…"), rsx! { Paperclip { size: 13 } }, move || actions.pick_files.call(())),
                plain_item("folder", t!("Add folder…"), rsx! { FolderPlus { size: 13 } }, move || actions.add_directory.call(())),
                plain_item("file", t!("Mention a file or session"), rsx! { AtSign { size: 13 } }, move || actions.insert_trigger.call("@")),
                plain_item("command", t!("Commands"), rsx! { Slash { size: 13 } }, move || actions.insert_trigger.call("/")),
            ],
            ..BarMenuContent::default()
        },
        ComposerMenuKind::Mode => {
            let modes = mode_choices(status);
            if modes.is_empty() {
                return only_note(t!("Permission mode"), t!("This agent didn't report any modes"));
            }
            let rules = plain_item("rules", t!("View or add rules…"), rsx! { ListChecks { size: 13 } }, move || actions.open_rules.call(()));
            BarMenuContent {
                header: Some(t!("Permission mode · ⇧⇥ cycles through them")),
                items: choice_items(modes, status.permission_mode.as_deref(), actions.set_permission_mode),
                groups: vec![BarMenuGroup { header: t!("Permission rules"), items: vec![rules] }],
                ..BarMenuContent::default()
            }
        }
        ComposerMenuKind::Model => model_menu(head, actions),
        ComposerMenuKind::Effort => {
            let levels = effort_choices(status);
            if levels.is_empty() {
                return only_note(t!("Effort"), t!("This model doesn't take an effort level"));
            }
            let items = choice_items(levels, status.effort.as_deref(), actions.set_effort);
            BarMenuContent { header: Some(t!("Effort")), items, ..BarMenuContent::default() }
        }
    }
}

fn model_menu(head: &SessionHead, actions: BarMenuActions) -> BarMenuContent {
    if head.models.groups.is_empty() {
        return only_note(t!("Model"), t!("The agent didn't report any models to choose from"));
    }
    let models = head.models.groups.iter().map(|group| {
        let item = |item: &shared_session::SessionModelItem| {
            let key = item.key.clone();
            BarMenuItem {
                id: item.key.clone(),
                title: item.label.clone(),
                subtitle: item.detail.clone(),
                checked: item.current,
                icon: None,
                on_select: RowAction::new(move || actions.set_model.call(key.clone())),
            }
        };
        BarMenuGroup { header: group.label.clone(), items: group.items.iter().map(item).collect() }
    });
    let levels = effort_choices(&head.status);
    let effort =
        (!levels.is_empty()).then(|| BarMenuGroup { header: t!("Effort"), items: choice_items(levels, head.status.effort.as_deref(), actions.set_effort) });
    let extras = head.extra_options.iter().map(|option| {
        let item = |choice: &shared_session::SessionExtraChoice| {
            let picked = (option.id.clone(), choice.value.clone());
            BarMenuItem {
                id: format!("{}:{}", option.id, choice.value),
                title: choice.label.clone(),
                subtitle: choice.detail.clone(),
                checked: choice.value == option.current,
                icon: None,
                on_select: RowAction::new(move || actions.set_option.call(picked.clone())),
            }
        };
        BarMenuGroup { header: option.label.clone(), items: option.choices.iter().map(item).collect() }
    });
    BarMenuContent { groups: models.chain(effort).chain(extras).collect(), ..BarMenuContent::default() }
}

const MODE_SETTLE_MS: u32 = 1_500;

/// `shakes` counts the refused changes, so a view can shake its button.
#[derive(Clone, Copy, PartialEq)]
pub struct PermissionModeRequest {
    pub shakes: i64,
    pub request: Callback<String>,
}

pub fn use_permission_mode_request(session_id: &str, current: Option<&str>, on_failure: Callback<jskit::Error>) -> PermissionModeRequest {
    let intent = use_session_intent();
    let mut shakes = use_signal(|| 0i64);
    let mut mode = use_hook(|| CopyValue::new(None::<String>));
    mode.set(current.map(str::to_owned));
    let check = use_timer();
    let id = session_id.to_owned();
    let request = use_callback(move |value: String| {
        check.clear();
        let asked = intent.call::<intents::SessionSetPermissionMode>(SessionSetPermissionModeArgs { id: id.clone(), value: value.clone() });
        spawn(async move {
            if let Err(error) = asked.await {
                check.clear();
                shakes += 1;
                on_failure.call(error);
            }
        });
        check.set(MODE_SETTLE_MS, move || {
            if mode.peek().as_ref() != Some(&value) {
                shakes += 1;
            }
        });
    });
    PermissionModeRequest { shakes: shakes(), request }
}

const ULTRATHINK: &str = "ultrathink";

#[component]
pub fn InputNotes(
    status: LiveSessionStatus,
    capabilities: AgentCapabilities,
    draft: String,
    vim: Option<Rc<VimState>>,
    stashed: bool,
    hint: Option<String>,
) -> Element {
    let limit = rate_limit_warning(&status, now_ms());
    let urgent = limit.as_ref().is_some_and(|limit| limit.urgent);
    let bar_status = if status.is_compacting == Some(true) && !urgent {
        Some(rsx! { span { class: "ss-bar-status truncate", role: "status", Spinner { size: 12.0 } {t!("Compacting the conversation…")} } })
    } else {
        let mcp = || status.mcp_servers.as_ref().and_then(|servers| mcp_warning(servers)).map(|text| StatusWarning { text, urgent: false });
        let warning = if urgent { limit } else { auto_compact_warning(&status).or(limit).or_else(mcp) };
        warning.map(|warning| rsx! { span { class: "ss-bar-status truncate", "data-warn": warning.urgent.then_some("true"), "{warning.text}" } })
    };
    let vim_label = vim.map(|vim| vim.mode.label()).unwrap_or_default();
    let shell_mode = draft.starts_with('!');
    let ultrathink = capabilities.ultrathink_keyword && re!("(?i)(?<![0-9A-Za-z_])ultrathink(?![0-9A-Za-z_])").test(&draft);
    if vim_label.is_empty() && hint.is_none() && !stashed && !ultrathink && !shell_mode && bar_status.is_none() {
        return VNode::empty();
    }
    rsx! {
        div { class: "ss-input-notes",
            if !vim_label.is_empty() {
                span { class: "ss-vim-mode", "{vim_label}" }
            }
            if shell_mode {
                Chip { role: Role::Purple, {t!("! shell mode")} }
            }
            if ultrathink {
                span { class: "ss-ultrathink", "aria-label": ULTRATHINK,
                    for (index, char) in ULTRATHINK.chars().enumerate() {
                        span { key: "{index}", "data-hue": "{index % 7}", "{char}" }
                    }
                }
            }
            if stashed {
                span { title: t!("ctrl+s to bring it back"), {t!("› Stash")} }
            }
            if let Some(hint) = hint {
                span { "{hint}" }
            }
            span { class: "spacer" }
            {bar_status}
        }
    }
}
