use std::rc::Rc;

use shared_protocol::{GIT_INTENTS, GitCloneArgs, GitClonePreview, GitHubRepositoriesArgs, GitHubRepositoriesValue, GitHubRepositoryItem};
use ui_base::icons::{BookMarked, GitFork, Lock, RefreshCw};
use ui_base::prelude::*;
use ui_kit::ui::{Badge, BadgeVariant, ControlSize, Item, ItemDensity, ItemLayout, Tab as TabItem, TabList, Text, TextColor, TextType};
use ui_kit::{Button, ButtonVariant, Dialog, Field, IconButton, Size, Spinner, TextField, VirtualItem, VirtualList};

use crate::desk::{Report, choose_into, is_submit, matches_filter, put, use_desk, use_seed};
use crate::parts::PlannedPath;

const GITHUB: &str = "github";
const URL: &str = "url";
const ROW_HEIGHT: f64 = 28.0;
const GROUP_HEIGHT: f64 = 32.0;

#[derive(Clone, Debug, PartialEq)]
enum Row {
    Group(String),
    Repository(GitHubRepositoryItem),
}

fn repository_rows(value: Option<&GitHubRepositoriesValue>, filter: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    for group in value.iter().flat_map(|value| &value.groups) {
        let mut items = group.repositories.iter().filter(|item| matches_filter(&item.full_name, filter)).peekable();
        if items.peek().is_some() {
            rows.push(Row::Group(group.title.clone()));
            rows.extend(items.cloned().map(Row::Repository));
        }
    }
    rows
}

#[component]
pub fn CloneDialog(open: bool, on_close: EventHandler<()>, report: Report) -> Element {
    let desk = use_desk(report);
    let mut tab = use_signal(|| GITHUB);
    let mut filter = use_signal(String::new);
    let mut picked = use_signal(|| None::<GitHubRepositoryItem>);
    let mut typed = use_signal(String::new);
    let mut parent = use_signal(|| None::<String>);
    let mut refreshing = use_signal(|| false);
    let panel = use_id();
    use_seed(open, |open| {
        if *open {
            tab.set(GITHUB);
            filter.set(String::new());
            picked.set(None);
            typed.set(String::new());
            parent.set(None);
        }
    });
    let list = use_query::<GitHubRepositoriesValue>(GIT_INTENTS.git_hub_repositories, open.then(GitHubRepositoriesArgs::default));
    let is_git_hub = tab() == GITHUB;
    let url = if is_git_hub { picked.read().as_ref().map(|item| item.url.clone()).unwrap_or_default() } else { jskit::text::trim(&typed.read()).to_owned() };
    let preview = use_query::<GitClonePreview>(GIT_INTENTS.preview_clone, open.then(|| GitCloneArgs { url: url.clone(), parent: parent() }));
    let plan = preview.data();
    let has_url = !url.is_empty();
    let blocked = plan.as_ref().and_then(|plan| plan.blocked.clone());
    let is_blocked = has_url && blocked.is_some();
    let valid = has_url && plan.is_some() && blocked.is_none() && !preview.loading();

    let on_refresh = use_callback(move |()| {
        refreshing.set(true);
        let refetch = ScopeHandle::current().once(move || list.refetch());
        desk.ask(GIT_INTENTS.git_hub_repositories, GitHubRepositoriesArgs { refresh: Some(true) }, None, move |answer: Result<Value>| {
            match answer {
                Ok(_) => refetch(),
                Err(failure) => report.error(failure.message()),
            }
            put(refreshing, false);
        });
    });
    let on_start = use_callback(move |url: String| {
        on_close.call(());
        desk.run(GIT_INTENTS.clone, GitCloneArgs { url, parent: parent.peek().clone() });
    });
    let on_submit = use_callback(move |()| {
        if valid {
            on_start.call(url.clone());
        }
    });
    let confirm_label = plan.as_ref().map_or_else(|| t!("Clone"), |plan| plan.confirm_label.clone());
    let location = plan.as_ref().map_or_else(|| "…".to_owned(), |plan| plan.location.clone());
    let hint = plan.as_ref().filter(|_| has_url).map(|plan| blocked.clone().unwrap_or_else(|| plan.hint.clone())).unwrap_or_default();
    let shell = shell::bridge();
    let has_shell = shell.is_some();
    let from = plan.map(|plan| plan.parent);
    let choose = use_callback(move |()| {
        if let Some(shell) = &shell {
            choose_into(shell, from.clone(), parent);
        }
    });
    rsx! {
        Dialog {
            open,
            on_close,
            title: t!("Clone a repository"),
            width: 560.0,
            actions: rsx! {
                Button { on_click: move |_| on_close.call(()), {t!("Cancel")} }
                Button { variant: ButtonVariant::Primary, disabled: !valid, on_click: move |_| on_submit.call(()), "{confirm_label}" }
            },
            TabList {
                role: "tablist",
                "aria-label": t!("Where to clone from"),
                size: ControlSize::Sm,
                value: tab(),
                on_change: move |next: String| tab.set(if next == URL { URL } else { GITHUB }),
                TabItem { value: GITHUB, label: "GitHub", panel_id: panel.clone() }
                TabItem { value: URL, label: "URL", panel_id: panel.clone() }
            }
            div { id: "{panel}", role: "tabpanel", "aria-label": if is_git_hub { "GitHub" } else { "URL" },
                if is_git_hub {
                    GitHubList { list, refreshing, filter, picked, on_submit, on_start, on_refresh }
                } else {
                    Field {
                        label: t!("Repository URL"),
                        hint: rsx! { {t!("For a GitHub repository, owner/name is enough. The clone URL follows gh's git protocol.")} },
                        TextField {
                            auto_focus: true,
                            placeholder: t!("https://github.com/owner/name.git or owner/name"),
                            value: typed(),
                            on_change: move |next| typed.set(next),
                            on_key_down: move |event: KeyboardEvent| {
                                if is_submit(&event) {
                                    on_submit.call(());
                                }
                            },
                        }
                    }
                }
            }
            PlannedPath { location, blocked: is_blocked, on_change: has_shell.then_some(choose) }
            Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, class: "git-clone-hint", "data-blocked": "{is_blocked}", "{hint}" }
        }
    }
}

#[component]
fn GitHubList(
    list: Query<GitHubRepositoriesValue>,
    refreshing: Signal<bool>,
    filter: Signal<String>,
    picked: Signal<Option<GitHubRepositoryItem>>,
    on_submit: EventHandler<()>,
    on_start: EventHandler<String>,
    on_refresh: EventHandler<()>,
) -> Element {
    let rows = use_memo(move || Rc::new(list.with(|value| repository_rows(value, &filter.read()))));
    let loading = list.loading() || refreshing();
    let (is_loaded, login, failure) =
        list.with(|value| (value.is_some(), value.and_then(|value| value.login.clone()), value.and_then(|value| value.error.clone())));
    let failure = failure.or_else(|| list.error());
    let needle = jskit::text::trim(&filter.read()).to_owned();
    let on_pick = use_callback(move |item: GitHubRepositoryItem| picked.set(Some(item)));
    let render = move |row: VirtualItem<Row>| match row.value() {
        Row::Group(title) => rsx! { Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, class: "git-clone-group", "{title}" } },
        Row::Repository(item) => {
            let is_picked = picked.read().as_ref().is_some_and(|picked| picked.full_name == item.full_name);
            rsx! { RepositoryRow { item, picked: is_picked, on_pick, on_start } }
        }
    };
    let note = match login {
        _ if !needle.is_empty() => t!("No repositories match \"{filter}\".", filter = needle),
        Some(login) => t!("{login} has no repositories to show.", login = login),
        None => t!("This account has no repositories to show."),
    };
    rsx! {
        div { class: "git-clone-github",
            div { class: "git-clone-filter",
                TextField {
                    auto_focus: true,
                    placeholder: t!("Filter your repositories"),
                    value: filter(),
                    on_change: move |next| filter.set(next),
                    on_key_down: move |event: KeyboardEvent| {
                        if !is_submit(&event) {
                            return;
                        }
                        let first = rows.read().iter().find_map(|row| match row {
                            Row::Repository(item) => Some(item.clone()),
                            Row::Group(_) => None,
                        });
                        match first.filter(|_| picked.peek().is_none()) {
                            Some(first) => picked.set(Some(first)),
                            None => on_submit.call(()),
                        }
                    },
                }
                IconButton { label: t!("Refresh list"), size: Size::Md, pending: loading, disabled: loading, on_click: move |_| on_refresh.call(()), RefreshCw { size: 16 } }
            }
            div { class: "git-clone-list", role: "listbox", "aria-label": t!("GitHub repositories"),
                if let Some(failure) = failure {
                    div { class: "git-clone-note", "{failure}" " " {t!("To clone by URL, use the URL tab.")} }
                } else if !is_loaded {
                    div { class: "git-clone-note", Spinner {} {t!("Loading repositories from GitHub…")} }
                } else if rows.read().is_empty() {
                    div { class: "git-clone-note", "{note}" }
                } else {
                    VirtualList {
                        class: "git-clone-scroll",
                        items: rows(),
                        overscan: 12,
                        item_key: move |row: VirtualItem<Row>| match &*row {
                            Row::Group(title) => format!("group:{title}"),
                            Row::Repository(item) => item.full_name.clone(),
                        },
                        estimate_size: move |row: VirtualItem<Row>| match &*row {
                            Row::Group(_) => GROUP_HEIGHT,
                            Row::Repository(_) => ROW_HEIGHT,
                        },
                        render,
                    }
                }
            }
        }
    }
}

#[component]
fn RepositoryRow(item: GitHubRepositoryItem, picked: bool, on_pick: EventHandler<GitHubRepositoryItem>, on_start: EventHandler<String>) -> Element {
    let icon = if item.private {
        rsx! { Lock { size: 16 } }
    } else if item.fork {
        rsx! { GitFork { size: 16 } }
    } else {
        rsx! { BookMarked { size: 16 } }
    };
    let title = item.description.clone().unwrap_or_else(|| item.full_name.clone());
    let url = item.url.clone();
    let clicked = item.clone();
    let marks = (item.archived || item.listed.is_some()).then(|| {
        rsx! {
            span { class: "git-file-end",
                if item.archived {
                    Badge { variant: BadgeVariant::Neutral, label: t!("Archived") }
                }
                if item.listed.is_some() {
                    Badge { variant: BadgeVariant::Neutral, label: t!("Already added") }
                }
            }
        }
    });
    rsx! {
        Item {
            r#as: "div",
            role: "option",
            "aria-selected": "{picked}",
            is_selected: picked,
            density: ItemDensity::Compact,
            layout: ItemLayout::Inline,
            class: "git-clone-row",
            title,
            on_click: move |_| on_pick.call(clicked.clone()),
            on_double_click: move |_| on_start.call(url.clone()),
            start_content: rsx! { span { class: "git-picker-icon", {icon} } },
            label: rsx! { "{item.name}" },
            description: item.description.clone().map(|description| rsx! { "{description}" }),
            end_content: marks,
        }
    }
}

#[cfg(test)]
mod tests {
    use shared_protocol::GitHubRepositoryGroup;

    use super::*;

    fn item(full_name: &str) -> GitHubRepositoryItem {
        GitHubRepositoryItem { full_name: full_name.to_owned(), ..GitHubRepositoryItem::default() }
    }

    #[test]
    fn 걸러서_빈_묶음은_머리도_보이지_않는다() {
        let group =
            |title: &str, names: &[&str]| GitHubRepositoryGroup { title: title.to_owned(), repositories: names.iter().map(|name| item(name)).collect() };
        let value =
            GitHubRepositoriesValue { groups: vec![group("me", &["me/app", "me/wiki"]), group("org", &["org/app"])], ..GitHubRepositoriesValue::default() };
        let kept = repository_rows(Some(&value), " WIKI");
        assert_eq!(kept, [Row::Group("me".to_owned()), Row::Repository(item("me/wiki"))]);
        assert_eq!(repository_rows(Some(&value), "").len(), 5);
        assert_eq!(repository_rows(None, ""), []);
    }
}
