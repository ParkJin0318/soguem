use std::collections::HashMap;

use jskit::time;
use shared_protocol::{GIT_INTENTS, GIT_TOPIC, GitAddRepositoryArgs, GitChangedFile, GitCommitMessage, GitStateValue, GitWatchArgs, NoArgs};
use ui_base::icons::{AlertTriangle, ChevronDown, ChevronUp, FolderGit2};
use ui_base::prelude::*;
use ui_kit::ui::{Badge, BadgeVariant, Banner, BannerContainer, BannerStatus, ControlSize, EmptyState, Tab, TabList, Text, TextColor, TextType};
use ui_kit::{Button, ButtonVariant, DetailBar, DetailColumn, IconButton, ListColumn, ListDetail, PageHeader, Size, Spinner};

use crate::changes::{ChangesDetail, ChangesSelection, ChangesSidebar, CommitDraft, kept_selection};
use crate::clone::CloneDialog;
use crate::desk::{Report, use_desk};
use crate::diff::{DEFAULT_VIEW, DiffView};
use crate::fixture_route::git_fixture_requested;
use crate::history::{HistoryDetail, HistorySidebar};
use crate::status_bar::StatusBar;
use crate::toolbar::{RemoteButton, Toolbar, add_local_repository};
use crate::workbench::EntryPane;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Pane {
    #[default]
    Changes,
    History,
}

impl Pane {
    fn of(value: &str) -> Self {
        if value == "history" { Pane::History } else { Pane::Changes }
    }

    fn value(self) -> &'static str {
        match self {
            Pane::Changes => "changes",
            Pane::History => "history",
        }
    }

    fn label(self) -> String {
        match self {
            Pane::Changes => t!("Changes"),
            Pane::History => t!("History"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Local {
    pane: Pane,
    changes: Option<ChangesSelection>,
    commits: Vec<String>,
    reading: bool,
    draft: CommitDraft,
}

enum Patch {
    Pane(Pane),
    Changes(ChangesSelection),
    Commits(Vec<String>),
    Reading(bool),
    Draft(CommitDraft),
    Rewrite(CommitDraft),
}

impl Local {
    fn apply(&mut self, patch: Patch) {
        match patch {
            Patch::Pane(pane) => self.pane = pane,
            Patch::Changes(changes) => self.changes = Some(changes),
            Patch::Commits(commits) => self.commits = commits,
            Patch::Reading(reading) => self.reading = reading,
            Patch::Draft(draft) => self.draft = draft,
            Patch::Rewrite(draft) => {
                self.pane = Pane::Changes;
                self.reading = false;
                self.draft = draft;
            }
        }
    }

    fn swap(&self, changes: Option<&ChangesSelection>) -> Option<String> {
        if self.pane == Pane::History {
            return Some(self.commits.join("\n"));
        }
        changes.map(|changes| match changes {
            ChangesSelection::File(path) => path.clone(),
            ChangesSelection::Files(paths) => paths.join("\n"),
            ChangesSelection::Stash => "stash".to_owned(),
        })
    }
}

fn stepped(files: &[GitChangedFile], at: Option<usize>, by: isize) -> Option<ChangesSelection> {
    let next = files.get(at?.checked_add_signed(by)?)?;
    Some(ChangesSelection::File(next.path.clone()))
}

fn step_key(event: &KeyboardEvent) -> Option<isize> {
    if event.modifiers() != Modifiers::ALT {
        return None;
    }
    match event.key() {
        Key::ArrowUp => Some(-1),
        Key::ArrowDown => Some(1),
        _ => None,
    }
}

#[component]
pub fn GitView(active: bool) -> Element {
    let core = use_core();
    let state = use_topic::<GitStateValue>(GIT_TOPIC);
    let viewer = use_id();
    let panel = use_id();
    let mut locals = use_signal(HashMap::<String, Local>::new);
    let mut view = use_signal(|| DEFAULT_VIEW);
    let mut error = use_signal(|| None::<String>);
    let mut message = use_signal(|| None::<String>);
    let mut cloning = use_signal(|| false);
    let report = Report::new(error, message);
    let desk = use_desk(report);

    use_mount(move || {
        if git_fixture_requested()
            && let Some(client) = core.daemon_client()
        {
            crate::dev_fixture::install(&client);
        }
    });
    use_layout(active, move || {
        active.then(|| {
            let watch = move |on: bool| {
                core.intent(GIT_INTENTS.watch, GitWatchArgs { viewer: viewer.clone(), on }, None);
            };
            watch(true);
            move || watch(false)
        })
    });

    let now = state();
    let repository = now.as_ref().and_then(|state| state.repository.clone());
    let id = repository.as_ref().map(|repository| repository.id.clone()).unwrap_or_default();
    let local = locals.read().get(&id).cloned().unwrap_or_default();
    let update = use_callback(move |(id, patch): (String, Patch)| locals.write().entry(id).or_default().apply(patch));
    let change = use_callback(move |patch: Patch| update.call((id.clone(), patch)));
    let on_draft = use_callback(move |(id, draft): (String, CommitDraft)| update.call((id, Patch::Draft(draft))));
    let on_amend = use_callback(move |(id, message): (String, GitCommitMessage)| update.call((id, Patch::Rewrite(CommitDraft::of(message, true)))));
    let on_undone = use_callback(move |(id, message): (String, GitCommitMessage)| update.call((id, Patch::Rewrite(CommitDraft::of(message, false)))));
    let on_select = use_callback(move |selection: ChangesSelection| change.call(Patch::Changes(selection)));
    let on_reset = use_callback(move |()| change.call(Patch::Pane(Pane::Changes)));
    let on_commits = use_callback(move |commits: Vec<String>| change.call(Patch::Commits(commits)));
    let on_open = use_callback(move |()| change.call(Patch::Reading(true)));
    let on_view = use_callback(move |next: DiffView| view.set(next));
    let on_open_submodule = use_callback(move |path: String| desk.run(GIT_INTENTS.add_repository, GitAddRepositoryArgs { path }));

    let files = repository.as_ref().map(|repository| repository.files.clone()).unwrap_or_default();
    let changes = repository.as_ref().and_then(|repository| kept_selection(repository, local.changes.as_ref()));
    let at = match &changes {
        Some(ChangesSelection::File(path)) if local.pane == Pane::Changes => files.iter().position(|file| file.path == *path),
        _ => None,
    };
    let count = files.len();
    let step = use_callback(move |by: isize| {
        if let Some(next) = stepped(&files, at, by) {
            change.call(Patch::Changes(next));
        }
    });

    let Some(now) = now else {
        return rsx! {
            div { class: "git",
                div { class: "git-center", Spinner {} }
            }
        };
    };
    let ready = repository.clone().filter(|repository| repository.error.is_none());
    let has_choice = if local.pane == Pane::Changes { changes.is_some() } else { !local.commits.is_empty() };
    let shown = ready.is_some() && local.reading && has_choice;
    let told = message();
    let notice = told.clone().or_else(|| repository.as_ref().and_then(|repository| repository.notice.clone()));
    let notice = notice.map(|text| (if told.is_some() { "message" } else { "notice" }, text));
    let is_told = told.is_some();
    let conflict = repository.as_ref().and_then(|repository| Some((repository.conflict.clone()?, repository.busy.is_some())));

    let list = match &repository {
        None if now.repositories.is_empty() => {
            let actions = rsx! {
                Button { variant: ButtonVariant::Primary, on_click: move |_| cloning.set(true), {t!("Clone repository…")} }
                if shell::bridge().is_some() {
                    Button { on_click: move |_| add_local_repository(desk, None), {t!("Add local repository…")} }
                }
            };
            rsx! {
                EmptyState {
                    class: "git-empty",
                    icon: rsx! { FolderGit2 { size: 24 } },
                    title: rsx! { {t!("No repositories")} },
                    description: rsx! { {t!("Clone a GitHub repository or add a repository on this Mac.")} },
                    actions,
                }
            }
        }
        None => rsx! { div { class: "git-center", Spinner {} } },
        Some(broken) if broken.error.is_some() => {
            let error = broken.error.clone().unwrap_or_default();
            rsx! {
                EmptyState {
                    class: "git-empty",
                    icon: rsx! { AlertTriangle { size: 24 } },
                    title: rsx! { {t!("Couldn't read the repository")} },
                    description: rsx! { "{error}" },
                }
            }
        }
        Some(repository) => {
            let badge = (count > 0).then(|| rsx! { Badge { variant: BadgeVariant::Neutral, label: count } });
            rsx! {
                TabList {
                    class: "git-pane-tabs",
                    role: "tablist",
                    "aria-label": t!("Changes and history"),
                    size: ControlSize::Sm,
                    value: local.pane.value(),
                    on_change: move |pane: String| change.call(Patch::Pane(Pane::of(&pane))),
                    Tab { value: Pane::Changes.value(), label: Pane::Changes.label(), panel_id: panel.clone(), end_content: badge }
                    Tab { value: Pane::History.value(), label: Pane::History.label(), panel_id: panel.clone() }
                }
                div { id: "{panel}", role: "tabpanel", "aria-label": local.pane.label(), class: "git-pane",
                    if local.pane == Pane::Changes {
                        ChangesSidebar {
                            repository: repository.clone(),
                            selection: changes.clone(),
                            on_select,
                            on_open,
                            draft: local.draft.clone(),
                            on_draft,
                            report,
                            on_show_history: move |()| change.call(Patch::Pane(Pane::History)),
                        }
                    } else {
                        HistorySidebar {
                            repository: repository.clone(),
                            selected: local.commits.clone(),
                            on_select: on_commits,
                            on_open,
                            on_amend,
                            on_undone,
                            on_reset,
                            drawn_at: time::now_ms(),
                            report,
                        }
                    }
                }
            }
        }
    };
    let actions = at.map(|at| {
        rsx! {
            Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, "{at + 1}" " / " "{count}" }
            IconButton { size: Size::Sm, label: t!("Previous file (⌥↑)"), disabled: at == 0, on_click: move |_| step.call(-1), ChevronUp { size: 16 } }
            IconButton { size: Size::Sm, label: t!("Next file (⌥↓)"), disabled: at + 1 == count, on_click: move |_| step.call(1), ChevronDown { size: 16 } }
        }
    });
    let detail = ready.clone().filter(|_| shown).map(|ready| {
        if local.pane == Pane::Changes {
            rsx! { ChangesDetail { repository: ready, selection: changes.clone(), view: view(), on_view, report } }
        } else {
            rsx! {
                for id in [ready.id] {
                    HistoryDetail { key: "{id}", shas: local.commits.clone(), drawn_at: time::now_ms(), view: view(), on_view, on_open_submodule }
                }
            }
        }
    });

    let on_detail_key = move |event: KeyboardEvent| {
        if at.is_some()
            && let Some(by) = step_key(&event)
        {
            event.prevent_default();
            step.call(by);
        }
    };

    rsx! {
        div { class: "git",
            if let Some(text) = error() {
                EntryPane { class: "git-banner-slot",
                    Banner {
                        class: "git-banner",
                        container: BannerContainer::Section,
                        status: BannerStatus::Error,
                        role: "alert",
                        title: rsx! { span { class: "selectable", "{text}" } },
                        is_dismissable: true,
                        dismiss_label: t!("Close"),
                        on_dismiss: move |()| error.set(None),
                    }
                }
            }
            if let Some((conflict, is_busy)) = conflict {
                EntryPane { class: "git-banner-slot",
                    Banner {
                        class: "git-banner",
                        container: BannerContainer::Section,
                        status: BannerStatus::Warning,
                        title: rsx! { "{conflict.title}" },
                        description: rsx! { "{conflict.detail}" },
                        end_content: rsx! {
                            Button { size: Size::Sm, disabled: is_busy, on_click: move |_| desk.run(GIT_INTENTS.abort_conflict, NoArgs), "{conflict.abort_label}" }
                            Button {
                                size: Size::Sm,
                                variant: ButtonVariant::Primary,
                                disabled: !conflict.can_continue || is_busy,
                                on_click: move |_| desk.act_plain(GIT_INTENTS.continue_conflict),
                                "{conflict.continue_label}"
                            }
                        },
                    }
                }
            }
            for item in now.cloning.iter().flatten() {
                EntryPane { key: "{item.location}", class: "git-banner-slot",
                    Banner {
                        class: "git-banner",
                        container: BannerContainer::Section,
                        status: BannerStatus::Info,
                        icon: rsx! { Spinner { size: 14 } },
                        title: rsx! { {t!("Cloning {name}", name = item.name.clone())} },
                        description: rsx! { "{item.location}" },
                    }
                }
            }
            for (key, text) in notice {
                EntryPane { key: "{key}", class: "git-banner-slot",
                    Banner {
                        class: "git-banner",
                        container: BannerContainer::Section,
                        status: BannerStatus::Info,
                        title: rsx! { "{text}" },
                        is_dismissable: is_told,
                        dismiss_label: is_told.then(|| t!("Close")),
                        on_dismiss: move |()| message.set(None),
                    }
                }
            }
            ListDetail {
                class: "git-split",
                open: shown,
                on_back: move |()| change.call(Patch::Reading(false)),
                back_label: local.pane.label(),
                rest: rsx! { CloneDialog { open: cloning(), on_close: move |()| cloning.set(false), report } },
                ListColumn { label: t!("Changes and history"),
                    PageHeader { title: rsx! { "Git" }, divider: false,
                        if let Some(repository) = ready {
                            RemoteButton { repository, report }
                        }
                    }
                    Toolbar { state: now.clone(), report, on_clone: move |()| cloning.set(true) }
                    {list}
                }
                DetailColumn {
                    attributes: vec![onkeydown(on_detail_key)],
                    swap: local.swap(changes.as_ref()),
                    bar: rsx! { DetailBar { actions } },
                    {detail}
                }
            }
            StatusBar { state: now, repository }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::changed_file;

    #[test]
    fn 한_칸씩_옆_파일로_간다() {
        let files = [changed_file("a"), changed_file("b")];
        assert_eq!(stepped(&files, Some(0), 1), Some(ChangesSelection::File("b".to_owned())));
        assert_eq!(stepped(&files, Some(0), -1), None);
        assert_eq!(stepped(&files, Some(1), 1), None);
        assert_eq!(stepped(&files, None, 1), None);
    }

    #[test]
    fn 고치거나_되돌리면_변경_칸으로_돌아온다() {
        let mut local = Local { pane: Pane::History, reading: true, commits: vec!["a".to_owned()], ..Local::default() };
        let draft = CommitDraft { summary: "요약".to_owned(), amend: true, ..CommitDraft::default() };
        local.apply(Patch::Rewrite(draft.clone()));
        assert_eq!((local.pane, local.reading, local.commits.len()), (Pane::Changes, false, 1));
        assert_eq!(local.draft, draft);
    }

    #[test]
    fn 고른_것마다_갈아_끼울_이름이_다르다() {
        let mut local = Local { commits: vec!["a".to_owned(), "b".to_owned()], ..Local::default() };
        assert_eq!(local.swap(None), None);
        assert_eq!(local.swap(Some(&ChangesSelection::Stash)).as_deref(), Some("stash"));
        assert_eq!(local.swap(Some(&ChangesSelection::Files(local.commits.clone()))).as_deref(), Some("a\nb"));
        local.apply(Patch::Pane(Pane::History));
        assert_eq!(local.swap(Some(&ChangesSelection::Stash)).as_deref(), Some("a\nb"));
    }
}
