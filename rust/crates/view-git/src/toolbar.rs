use shared_protocol::{
    GIT_INTENTS, GitAddRepositoryArgs, GitAddWorktreeArgs, GitBranchItem, GitBranchesArgs, GitBranchesValue, GitChangesChoice, GitCheckoutArgs,
    GitCreateBranchArgs, GitDeleteBranchArgs, GitMergeArgs, GitMoveWorktreeArgs, GitPullAllValue, GitPushArgs, GitRemoteActionKind, GitRemoveWorktreeArgs,
    GitRenameBranchArgs, GitRepositoryItem, GitRepositoryValue, GitStateValue, GitSwitchWorktreeArgs, GitWorktreeItem, GitWorktreePreview, IDArgs, NoArgs,
};
use ui_base::icons::{ArrowDown, ArrowUp, ChevronDown, CloudOff, FolderGit2, FolderTree, GitBranch, Lock, Plus, RefreshCw, Trash2, UploadCloud};
use ui_base::prelude::*;
use ui_kit::ui::{
    Badge, BadgeVariant, Button as ToolButton, ButtonSize, ButtonVariant as ToolVariant, CrossAlign, Text, TextColor, TextType, Toolbar as Bar, ToolbarSize,
    VStack,
};
use ui_kit::{
    Button, ButtonVariant, ConfirmDialog, ContextMenu, ContextMenuAt, Dialog, Field, IconButton, Menu, MenuAlign, MenuItem, MenuTrigger, Size, Spinner,
    TextField, Toggle, write_clipboard,
};

use crate::cleanup::{CleanupDialog, PullAllDialog};
use crate::desk::{Desk, Report, choose_into, is_submit, joined, matches_filter, open_page, put, reveal, use_desk, use_seed};
use crate::dropdown::{Picker, PickerBody, PickerFoot, PickerGroup, PickerHead, PickerNote, PickerRow, PickerTrigger, RowMenu, current_icon};
use crate::parts::PlannedPath;

#[derive(Clone, Debug, Default, PartialEq)]
struct NewWorktree {
    name: String,
    branch: String,
}

impl NewWorktree {
    fn of_branch(repository: &str, branch: String) -> Self {
        NewWorktree { name: format!("{repository}-{}", branch.replace('/', "-")), branch }
    }
}

fn some_trimmed(text: &str) -> Option<String> {
    Some(jskit::text::trim(text).to_owned()).filter(|text| !text.is_empty())
}

fn selected_repository(state: &GitStateValue) -> Option<&GitRepositoryItem> {
    state.repositories.iter().find(|item| Some(&item.id) == state.selected_id.as_ref())
}

#[component]
pub fn Toolbar(state: GitStateValue, report: Report, on_clone: EventHandler<()>) -> Element {
    let desk = use_desk(report);
    let mut adding = use_signal(|| None::<NewWorktree>);
    let mut cleaning = use_signal(|| false);
    let mut pulling = use_signal(|| false);
    let mut pulled = use_signal(|| None::<GitPullAllValue>);
    let is_pulling = state.pull_all.is_some();
    let start_pull_all = move |()| {
        pulling.set(true);
        if is_pulling {
            return;
        }
        pulled.set(None);
        desk.ask(GIT_INTENTS.pull_all, NoArgs, Some(GIT_INTENTS.pull_all), move |answer: Result<GitPullAllValue>| match answer {
            Ok(result) => put(pulled, Some(result)),
            Err(failure) => {
                put(pulling, false);
                put(pulled, None);
                report.error(failure.message());
            }
        });
    };
    let selected = state.selected_id.clone();
    let add_worktree = move |id: String| {
        if Some(&id) == selected.as_ref() {
            adding.set(Some(NewWorktree::default()));
            return;
        }
        desk.then(GIT_INTENTS.select, IDArgs { id }, move |_: Value| put(adding, Some(NewWorktree::default())));
    };
    let on_added = use_callback(move |()| adding.set(None));
    let ready = state.repository.clone().filter(|repository| repository.error.is_none());
    let name = selected_repository(&state).map(|item| item.name.clone());
    let pull_value = state.pull_all.clone().or_else(|| pulled.cloned());
    rsx! {
        Bar {
            class: "git-toolbar",
            label: t!("Repository tools"),
            size: ToolbarSize::Md,
            gap: 1,
            start_content: rsx! {
                RepositoryPicker { state, report, on_clone, on_add_worktree: add_worktree, on_pull_all: start_pull_all }
                PullAllDialog {
                    open: pulling(),
                    value: pull_value,
                    on_close: move |()| {
                        pulling.set(false);
                        pulled.set(None);
                    },
                }
                if let Some(repository) = ready {
                    if repository.worktrees.len() > 1 {
                        WorktreePicker { repository: repository.clone(), report, on_add: move |()| adding.set(Some(NewWorktree::default())) }
                    }
                    BranchPicker {
                        repository: repository.clone(),
                        report,
                        on_cleanup: move |()| cleaning.set(true),
                        on_checkout_in_worktree: {
                            let name = name.unwrap_or_else(|| repository.name.clone());
                            move |branch| adding.set(Some(NewWorktree::of_branch(&name, branch)))
                        },
                    }
                    CleanupDialog { open: cleaning(), repository: repository.clone(), report, on_close: move |()| cleaning.set(false) }
                    AddWorktreeDialog { repository, initial: adding(), report, on_close: on_added }
                }
            },
        }
    }
}

pub(crate) fn add_local_repository(desk: Desk, initial: Option<String>) {
    let Some(shell) = shell::bridge() else { return };
    ScopeHandle::root().run(|| {
        spawn(async move {
            match shell.choose_directory(initial.as_deref()).await {
                Ok(Some(path)) if !path.is_empty() => desk.run(GIT_INTENTS.add_repository, GitAddRepositoryArgs { path }),
                Ok(_) => {}
                Err(failure) => desk.report().error(failure.message()),
            }
        });
    });
}

fn repository_text(item: &GitRepositoryItem) -> String {
    format!("{} {} {}", item.name, item.location, item.git_hub.as_ref().map_or("", |git_hub| &git_hub.full_name))
}

fn repository_description(item: &GitRepositoryItem) -> String {
    match &item.git_hub {
        _ if item.missing => t!("Not found · {location}", location = item.location.clone()),
        Some(git_hub) => git_hub.full_name.clone(),
        None => item.location.clone(),
    }
}

#[component]
fn RepositoryPicker(
    state: GitStateValue,
    report: Report,
    on_clone: EventHandler<()>,
    on_add_worktree: EventHandler<String>,
    on_pull_all: EventHandler<()>,
) -> Element {
    let desk = use_desk(report);
    let mut open = use_signal(|| false);
    let mut filter = use_signal(String::new);
    let shell = shell::bridge();
    let selected = state.selected_id.clone();
    let current = selected_repository(&state).cloned();
    let mut close = move || {
        open.set(false);
        filter.set(String::new());
    };
    let needle = filter();
    let visible: Vec<GitRepositoryItem> = state.repositories.iter().filter(|item| matches_filter(&repository_text(item), &needle)).cloned().collect();
    let pick = use_callback(move |id: String| {
        close();
        if Some(&id) != selected.as_ref() {
            desk.run(GIT_INTENTS.select, IDArgs { id });
        }
    });
    let mut add_items = vec![MenuItem::new(t!("Clone repository…"), move || {
        close();
        on_clone.call(());
    })];
    if shell.is_some() {
        let initial = current.as_ref().map(|item| item.id.clone());
        add_items.push(MenuItem::new(t!("Add local repository…"), move || {
            close();
            add_local_repository(desk, initial.clone());
        }));
    }
    let row_items = move |item: &GitRepositoryItem| -> Vec<MenuItem> {
        let (added, removed, copied, name) = (item.id.clone(), item.id.clone(), item.id.clone(), item.name.clone());
        let page = item.git_hub.as_ref().map(|git_hub| git_hub.web_url.clone());
        let mut items = vec![
            MenuItem::new(t!("New worktree…"), move || {
                close();
                on_add_worktree.call(added.clone());
            })
            .disabled(item.missing),
            MenuItem::new(t!("Copy name"), move || write_clipboard(&name)).divider(true),
            MenuItem::new(t!("Copy path"), move || write_clipboard(&copied)),
            MenuItem::new(t!("View on GitHub"), move || page.iter().for_each(|page| open_page(page))).divider(true).disabled(item.git_hub.is_none()),
        ];
        if let Some(shell) = shell.clone() {
            let shown = item.id.clone();
            items.push(MenuItem::new(t!("Show in Finder"), move || reveal(&shell, &shown)).disabled(item.missing));
        }
        items.push(
            MenuItem::new(t!("Remove from list"), move || desk.run(GIT_INTENTS.remove_repository, IDArgs { id: removed.clone() })).danger(true).divider(true),
        );
        items
    };
    let first = visible.iter().find(|item| !item.missing).map(|item| item.id.clone()).filter(|_| !jskit::text::trim(&needle).is_empty());
    let cloning = state.cloning.clone().unwrap_or_default();
    let label = current.map_or_else(|| t!("No repository"), |item| item.name);
    let pull_title = state.pull_all.as_ref().map(|pull| pull.title.clone());
    let is_pulling = pull_title.is_some();
    let foot = pull_title.unwrap_or_else(|| t!("Fetches, then pulls with fast-forward only."));
    rsx! {
        Picker {
            open: open(),
            on_open_change: move |next| if next { open.set(true) } else { close() },
            label: t!("Choose repository"),
            width: 380.0,
            trigger: move |trigger: PickerTrigger| rsx! {
                ToolButton {
                    attributes: trigger.attributes(),
                    class: "git-tool",
                    variant: ToolVariant::Ghost,
                    size: ButtonSize::Md,
                    label: label.clone(),
                    tooltip: t!("Current repository"),
                    icon: rsx! { FolderGit2 { size: 16 } },
                    end_content: rsx! { ChevronDown { size: 14, class: "git-tool-chevron" } },
                }
            },
            PickerHead {
                TextField {
                    auto_focus: true,
                    size: Size::Sm,
                    placeholder: t!("Filter repositories"),
                    value: needle.clone(),
                    on_change: move |next| filter.set(next),
                    on_key_down: move |event: KeyboardEvent| {
                        if let Some(first) = first.clone().filter(|_| is_submit(&event)) {
                            pick.call(first);
                        }
                    },
                }
                Menu {
                    align: MenuAlign::Right,
                    items: add_items,
                    trigger: move |MenuTrigger { open, .. }| rsx! {
                        Button { size: Size::Sm, "aria-haspopup": "menu", on_click: move |_| open.call(()), Plus { size: 14 } {t!("Add")} ChevronDown { size: 14 } }
                    },
                }
            }
            PickerBody { label: t!("Repositories"),
                if !cloning.is_empty() {
                    PickerGroup { {t!("Cloning")} }
                }
                for item in cloning.iter() {
                    PickerRow {
                        key: "{item.location}",
                        selected: false,
                        disabled: true,
                        icon: rsx! { Spinner { size: 14 } },
                        label: item.name.clone(),
                        description: item.location.clone(),
                        title: item.location.clone(),
                        on_pick: |()| {},
                    }
                }
                if state.repositories.is_empty() && cloning.is_empty() {
                    PickerNote { {t!("No repositories yet. Use Add to clone a GitHub repository or add a local one.")} }
                }
                if !state.repositories.is_empty() && visible.is_empty() {
                    PickerNote { {t!("No matching repositories.")} }
                }
                for item in visible {
                    PickerRow {
                        key: "{item.id}",
                        selected: Some(&item.id) == state.selected_id.as_ref(),
                        title: item.location.clone(),
                        label: item.name.clone(),
                        icon: current_icon(Some(&item.id) == state.selected_id.as_ref(), rsx! { FolderGit2 { size: 16 } }),
                        description: repository_description(&item),
                        menu: RowMenu { label: t!("Repository menu"), items: row_items(&item) },
                        on_pick: move |()| pick.call(item.id.clone()),
                    }
                }
            }
            if !state.repositories.is_empty() {
                PickerFoot {
                    Text { r#type: TextType::Supporting, color: TextColor::Secondary, class: "git-grow", "{foot}" }
                    Button {
                        size: Size::Sm,
                        on_click: move |_| {
                            close();
                            on_pull_all.call(());
                        },
                        if is_pulling {
                            Spinner { size: 14 }
                        } else {
                            ArrowDown { size: 14 }
                        }
                        {t!("Pull all repositories")}
                    }
                }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
enum BranchDialog {
    Create,
    Rename(String),
    Delete(GitBranchItem),
    Carry { branch: GitBranchItem, leave_label: String, bring_label: String },
}

fn branch_description(branch: &GitBranchItem) -> Option<String> {
    if !branch.remote_only && branch.at.is_none() && branch.worktree.is_none() {
        return None;
    }
    Some(joined([
        branch.worktree.as_ref().map(|worktree| t!("In use in the {name} worktree", name = worktree.name.clone())),
        branch.remote_only.then(|| t!("Only on the remote")),
        branch.at.as_ref().map(relative_time),
    ]))
}

#[component]
fn BranchPicker(repository: GitRepositoryValue, report: Report, on_checkout_in_worktree: EventHandler<String>, on_cleanup: EventHandler<()>) -> Element {
    let desk = use_desk(report);
    let mut open = use_signal(|| false);
    let mut filter = use_signal(String::new);
    let mut dialog = use_signal(|| None::<BranchDialog>);
    let args = open().then(|| GitBranchesArgs { filter: Some(filter()) });
    let branches =
        use_query_with::<GitBranchesValue>(GIT_INTENTS.branches, args, (repository.head.clone(), repository.branch.clone(), repository.stamp.clone()));
    let busy = repository.busy.is_some();
    let checkout = use_callback(move |(branch, changes): (GitBranchItem, Option<GitChangesChoice>)| {
        open.set(false);
        desk.run(GIT_INTENTS.checkout, GitCheckoutArgs { remote: branch.remote_only.then_some(true), branch: branch.name, changes });
    });
    let pick = use_callback(move |branch: GitBranchItem| {
        if branch.current {
            open.set(false);
            return;
        }
        let carried = branches.with(|value| value.filter(|value| value.has_changes).map(|value| (value.leave_label.clone(), value.bring_label.clone())));
        match carried.filter(|_| branch.worktree.is_none()) {
            Some((leave_label, bring_label)) => dialog.set(Some(BranchDialog::Carry { branch, leave_label, bring_label })),
            None => checkout.call((branch, None)),
        }
    });
    let into = repository.branch_label.clone();
    let menu_items = move |branch: &GitBranchItem| -> Vec<MenuItem> {
        let mut items = Vec::new();
        if !branch.current {
            let merged = branch.clone();
            items.push(MenuItem::new(t!("Merge into {branchLabel}", branchLabel = into.clone()), move || {
                open.set(false);
                let args = GitMergeArgs { branch: merged.name.clone(), remote: merged.remote_only.then_some(true) };
                desk.act(GIT_INTENTS.merge, args, || {});
            }));
        }
        if !branch.current && branch.worktree.is_none() {
            let name = branch.name.clone();
            items.push(MenuItem::new(t!("Checkout in new worktree…"), move || {
                open.set(false);
                on_checkout_in_worktree.call(name.clone());
            }));
        }
        if let Some(worktree) = &branch.worktree {
            let branch = branch.clone();
            items.push(MenuItem::new(t!("Switch to the {name} worktree", name = worktree.name.clone()), move || checkout.call((branch.clone(), None))));
        }
        if !branch.remote_only {
            let name = branch.name.clone();
            items.push(MenuItem::new(t!("Rename…"), move || dialog.set(Some(BranchDialog::Rename(name.clone())))).divider(true));
        }
        let copied = branch.name.clone();
        items.push(MenuItem::new(t!("Copy name"), move || write_clipboard(&copied)).divider(branch.remote_only));
        if !branch.remote_only && !branch.current && branch.worktree.is_none() {
            let branch = branch.clone();
            items.push(MenuItem::new(t!("Delete…"), move || dialog.set(Some(BranchDialog::Delete(branch.clone())))).danger(true).divider(true));
        }
        items
    };
    let error = branches.error();
    let value = branches.data();
    let is_waiting = value.is_none() && error.is_none();
    let groups = value.as_ref().map(|value| value.groups.clone());
    let (label, tooltip) = (repository.branch_label.clone(), repository.branch_detail.clone());
    let shown = dialog();
    let renaming = match &shown {
        Some(BranchDialog::Rename(name)) => Some(name.clone()),
        _ => None,
    };
    let deleting = match &shown {
        Some(BranchDialog::Delete(branch)) => Some(branch.clone()),
        _ => None,
    };
    let carry = match &shown {
        Some(BranchDialog::Carry { branch, leave_label, bring_label }) => Some((branch.clone(), Some(leave_label.clone()), Some(bring_label.clone()))),
        _ => None,
    };
    let (carried, leave_label, bring_label) = match carry {
        Some((branch, leave_label, bring_label)) => (Some(branch), leave_label, bring_label),
        None => (None, None, None),
    };
    let carry_text =
        carried.as_ref().map(|branch| t!("Choose what to do with your changes when you switch to {name}.", name = branch.name.clone())).unwrap_or_default();
    let settle = move |choice: GitChangesChoice| {
        let branch = carried.clone();
        move |_: MouseEvent| {
            if let Some(branch) = branch.clone() {
                checkout.call((branch, Some(choice)));
            }
            dialog.set(None);
        }
    };
    let create_hint = match &repository.branch {
        None => t!("Creates it from the current HEAD."),
        Some(branch) => t!("Creates it from {branch} and brings your uncommitted changes to the new branch.", branch = branch.clone()),
    };
    let renamed = renaming.clone();
    rsx! {
        Picker {
            open: open(),
            on_open_change: move |next| open.set(next),
            label: t!("Choose branch"),
            width: 380.0,
            trigger: move |trigger: PickerTrigger| rsx! {
                ToolButton {
                    attributes: trigger.attributes(),
                    class: "git-tool",
                    variant: ToolVariant::Ghost,
                    size: ButtonSize::Md,
                    label: label.clone(),
                    tooltip: tooltip.clone(),
                    is_disabled: busy,
                    icon: rsx! { GitBranch { size: 16 } },
                    end_content: rsx! { ChevronDown { size: 14, class: "git-tool-chevron" } },
                }
            },
            PickerHead {
                TextField { auto_focus: true, size: Size::Sm, placeholder: t!("Filter branches"), value: filter(), on_change: move |next| filter.set(next) }
                Button { size: Size::Sm, on_click: move |_| dialog.set(Some(BranchDialog::Create)), Plus { size: 14 } {t!("New branch")} }
            }
            PickerBody { label: t!("Branches"),
                if let Some(error) = error {
                    PickerNote { "{error}" }
                }
                if is_waiting {
                    PickerNote { Spinner {} }
                }
                if groups.as_ref().is_some_and(Vec::is_empty) {
                    PickerNote { {t!("No matching branches.")} }
                }
                for group in groups.into_iter().flatten() {
                    div { key: "{group.title}",
                        PickerGroup { "{group.title}" }
                        for branch in group.branches {
                            PickerRow {
                                key: "{branch_key(&branch)}",
                                selected: branch.current,
                                label: branch.name.clone(),
                                icon: current_icon(branch.current, rsx! { GitBranch { size: 16 } }),
                                description: branch_description(&branch),
                                menu: RowMenu { label: t!("Branch menu"), items: menu_items(&branch) },
                                mark: branch.worktree.as_ref().map(|worktree| {
                                    let path = worktree.path.clone();
                                    rsx! { span { class: "git-row-mark", title: "{path}", FolderTree { size: 14 } } }
                                }),
                                on_pick: move |()| pick.call(branch.clone()),
                            }
                        }
                    }
                }
            }
            PickerFoot {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, class: "git-grow",
                    {t!("Merged or remote-deleted branches, stashed changes, worktrees")}
                }
                Button {
                    size: Size::Sm,
                    disabled: busy,
                    on_click: move |_| {
                        open.set(false);
                        on_cleanup.call(());
                    },
                    {t!("Clean up…")}
                }
            }
        }
        NameDialog {
            open: shown == Some(BranchDialog::Create),
            title: t!("New branch"),
            confirm_label: t!("Create branch"),
            initial: "",
            hint: create_hint,
            on_close: move |()| dialog.set(None),
            on_submit: move |name| {
                dialog.set(None);
                open.set(false);
                desk.run(GIT_INTENTS.create_branch, GitCreateBranchArgs { name, from: None, changes: None });
            },
        }
        NameDialog {
            open: renaming.is_some(),
            title: t!("Rename branch"),
            confirm_label: t!("Rename"),
            initial: renaming.unwrap_or_default(),
            on_close: move |()| dialog.set(None),
            on_submit: move |next| {
                if let Some(name) = renamed.clone() {
                    dialog.set(None);
                    desk.run(GIT_INTENTS.rename_branch, GitRenameBranchArgs { name, next });
                }
            },
        }
        DeleteBranchDialog {
            branch: deleting,
            on_close: move |()| dialog.set(None),
            on_confirm: move |(name, remote): (String, bool)| {
                dialog.set(None);
                desk.run(GIT_INTENTS.delete_branch, GitDeleteBranchArgs { name, remote: remote.then_some(true) });
            },
        }
        Dialog {
            open: matches!(shown, Some(BranchDialog::Carry { .. })),
            on_close: move |()| dialog.set(None),
            title: t!("You have uncommitted changes"),
            actions: rsx! { Button { on_click: move |_| dialog.set(None), {t!("Cancel")} } },
            Text { color: TextColor::Secondary, "{carry_text}" }
            VStack { gap: 2, h_align: CrossAlign::Stretch,
                Button { variant: ButtonVariant::Primary, on_click: settle(GitChangesChoice::Stash), {leave_label.unwrap_or_else(|| t!("Stash my changes"))} }
                Button { on_click: settle(GitChangesChoice::Bring), {bring_label.unwrap_or_else(|| t!("Bring my changes"))} }
            }
        }
    }
}

pub(crate) fn branch_key(branch: &GitBranchItem) -> String {
    format!("{}{}", if branch.remote_only { "remote:" } else { "" }, branch.name)
}

#[component]
pub fn NameDialog(
    open: bool,
    title: String,
    confirm_label: String,
    initial: String,
    hint: Option<String>,
    placeholder: Option<String>,
    on_close: EventHandler<()>,
    on_submit: EventHandler<String>,
) -> Element {
    let mut name = use_signal(|| initial.clone());
    use_seed(open, |open| {
        if *open {
            name.set(initial.clone());
        }
    });
    let ready = some_trimmed(&name.read()).filter(|value| *value != initial);
    let typed = ready.clone();
    rsx! {
        Dialog {
            open,
            on_close,
            title,
            actions: rsx! {
                Button { on_click: move |_| on_close.call(()), {t!("Cancel")} }
                Button {
                    variant: ButtonVariant::Primary,
                    disabled: ready.is_none(),
                    on_click: move |_| {
                        if let Some(value) = ready.clone() {
                            on_submit.call(value);
                        }
                    },
                    "{confirm_label}"
                }
            },
            TextField {
                auto_focus: true,
                placeholder: placeholder.unwrap_or_else(|| t!("Branch name")),
                value: name(),
                on_change: move |next| name.set(next),
                on_key_down: move |event: KeyboardEvent| {
                    if let Some(value) = typed.clone().filter(|_| is_submit(&event)) {
                        on_submit.call(value);
                    }
                },
            }
            if let Some(hint) = hint {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, "{hint}" }
            }
        }
    }
}

#[component]
fn DeleteBranchDialog(branch: Option<GitBranchItem>, on_close: EventHandler<()>, on_confirm: EventHandler<(String, bool)>) -> Element {
    let mut remote = use_signal(|| false);
    let name = branch.as_ref().map(|branch| branch.name.clone());
    let text = name.clone().map(|name| t!("Deletes {name}. Any unmerged commits will be lost.", name = name)).unwrap_or_default();
    let upstream = branch.as_ref().and_then(|branch| branch.upstream.clone());
    rsx! {
        Dialog {
            open: branch.is_some(),
            on_close,
            title: t!("Delete branch"),
            actions: rsx! {
                Button { on_click: move |_| on_close.call(()), {t!("Cancel")} }
                Button {
                    variant: ButtonVariant::Danger,
                    on_click: move |_| {
                        if let Some(name) = name.clone() {
                            on_confirm.call((name, *remote.peek()));
                        }
                        remote.set(false);
                    },
                    Trash2 { size: 14 }
                    {t!("Delete")}
                }
            },
            Text { color: TextColor::Secondary, "{text}" }
            if let Some(upstream) = upstream {
                Toggle { checked: remote(), on_change: move |next| remote.set(next), label: t!("Also delete the remote branch ({upstream})", upstream = upstream) }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
struct WorktreeMenu {
    at: ContextMenuAt,
    worktree: GitWorktreeItem,
}

#[component]
fn WorktreePicker(repository: GitRepositoryValue, report: Report, on_add: EventHandler<()>) -> Element {
    let desk = use_desk(report);
    let mut open = use_signal(|| false);
    let mut filter = use_signal(String::new);
    let mut menu = use_signal(|| None::<WorktreeMenu>);
    let mut renaming = use_signal(|| None::<GitWorktreeItem>);
    let mut removing = use_signal(|| None::<GitWorktreeItem>);
    let shell = shell::bridge();
    let busy = repository.busy.is_some();
    let current = repository.worktrees.iter().find(|worktree| worktree.current).cloned();
    let needle = filter();
    let (main, others): (Vec<GitWorktreeItem>, Vec<GitWorktreeItem>) = repository
        .worktrees
        .iter()
        .filter(|worktree| matches_filter(&format!("{} {}", worktree.name, worktree.description), &needle))
        .cloned()
        .partition(|worktree| worktree.main);
    let groups: Vec<(String, Vec<GitWorktreeItem>)> =
        [(t!("Main worktree"), main), (t!("Other worktrees"), others)].into_iter().filter(|(_, items)| !items.is_empty()).collect();
    let missing = repository.worktrees.iter().any(|worktree| worktree.missing);
    let count = repository.worktrees.len();

    let pick = use_callback(move |worktree: GitWorktreeItem| {
        if worktree.missing {
            return;
        }
        open.set(false);
        if !worktree.current {
            desk.run(GIT_INTENTS.switch_worktree, GitSwitchWorktreeArgs { path: worktree.path });
        }
    });
    let items = move |worktree: &GitWorktreeItem| -> Vec<MenuItem> {
        let (renamed, removed, name, copied) = (worktree.clone(), worktree.clone(), worktree.name.clone(), worktree.path.clone());
        let mut items = vec![
            MenuItem::new(t!("Rename…"), move || renaming.set(Some(renamed.clone()))).disabled(worktree.locked.is_some() || worktree.missing),
            MenuItem::new(t!("Copy name"), move || write_clipboard(&name)).divider(true),
            MenuItem::new(t!("Copy path"), move || write_clipboard(&copied)),
        ];
        if let Some(shell) = shell.clone().filter(|_| !worktree.missing) {
            let path = worktree.path.clone();
            items.push(MenuItem::new(t!("Show in Finder"), move || reveal(&shell, &path)));
        }
        let label = if worktree.missing { t!("Prune from list") } else { t!("Delete…") };
        items.push(MenuItem::new(label, move || removing.set(Some(removed.clone()))).danger(true).divider(true).disabled(worktree.locked.is_some()));
        items
    };
    let label = current.as_ref().map_or_else(|| repository.name.clone(), |worktree| worktree.name.clone());
    let open_menu = use_callback(move |event: MouseEvent| {
        let Some(worktree) = current.clone() else { return };
        event.prevent_default();
        menu.set(Some(WorktreeMenu { at: ContextMenuAt::pointer(&event), worktree }));
    });
    let (at, menu_items) = match menu() {
        None => (None, Vec::new()),
        Some(WorktreeMenu { at, worktree }) => (Some(at), items(&worktree)),
    };
    let renamed = renaming();
    let renamed_path = renamed.as_ref().map(|worktree| worktree.path.clone());
    rsx! {
        Picker {
            open: open(),
            on_open_change: move |next| open.set(next),
            label: t!("Choose worktree"),
            width: 400.0,
            trigger: move |trigger: PickerTrigger| rsx! {
                ToolButton {
                    attributes: trigger.attributes().into_iter().chain([oncontextmenu(open_menu)]).collect::<Vec<_>>(),
                    class: "git-tool",
                    variant: ToolVariant::Ghost,
                    size: ButtonSize::Md,
                    label: label.clone(),
                    tooltip: t!("Current worktree"),
                    is_disabled: busy,
                    icon: rsx! { FolderTree { size: 16 } },
                    end_content: rsx! {
                        Badge { variant: BadgeVariant::Neutral, label: count }
                        ChevronDown { size: 14, class: "git-tool-chevron" }
                    },
                }
            },
            PickerHead {
                TextField { auto_focus: true, size: Size::Sm, placeholder: t!("Filter worktrees"), value: needle.clone(), on_change: move |next| filter.set(next) }
                Button {
                    size: Size::Sm,
                    on_click: move |_| {
                        open.set(false);
                        on_add.call(());
                    },
                    Plus { size: 14 }
                    {t!("New worktree")}
                }
            }
            PickerBody { label: t!("Worktrees"),
                if groups.is_empty() {
                    PickerNote { {t!("No matching worktrees.")} }
                }
                for (title , worktrees) in groups {
                    div { key: "{title}",
                        PickerGroup { "{title}" }
                        for worktree in worktrees {
                            PickerRow {
                                key: "{worktree.path}",
                                selected: worktree.current,
                                disabled: worktree.missing,
                                title: worktree.location.clone(),
                                label: worktree.name.clone(),
                                icon: current_icon(worktree.current, rsx! { FolderGit2 { size: 16 } }),
                                description: if worktree.missing {
                                    t!("Folder is missing · {location}", location = worktree.location.clone())
                                } else {
                                    worktree.description.clone()
                                },
                                menu: RowMenu { label: t!("Worktree menu"), items: items(&worktree) },
                                mark: worktree.locked.clone().filter(|_| !worktree.main).map(|locked| {
                                    rsx! { span { class: "git-row-mark", title: "{locked}", Lock { size: 14 } } }
                                }),
                                on_pick: move |()| pick.call(worktree.clone()),
                            }
                        }
                    }
                }
            }
            if missing {
                PickerFoot {
                    Text { r#type: TextType::Supporting, color: TextColor::Secondary, class: "git-grow", {t!("Some worktrees have missing folders.")} }
                    Button { size: Size::Sm, on_click: move |_| desk.run(GIT_INTENTS.prune_worktrees, NoArgs), {t!("Clean up")} }
                }
            }
        }
        ContextMenu { at, items: menu_items, on_close: move |()| menu.set(None) }
        NameDialog {
            open: renamed.is_some(),
            title: t!("Rename worktree"),
            confirm_label: t!("Rename"),
            initial: renamed.map(|worktree| worktree.name).unwrap_or_default(),
            placeholder: t!("Worktree name"),
            hint: t!("Renames it within the same folder. The branch stays the same."),
            on_close: move |()| renaming.set(None),
            on_submit: move |name| {
                if let Some(path) = renamed_path.clone() {
                    renaming.set(None);
                    desk.run(GIT_INTENTS.move_worktree, GitMoveWorktreeArgs { path, name });
                }
            },
        }
        RemoveWorktreeDialog {
            worktree: removing(),
            on_close: move |()| removing.set(None),
            on_confirm: move |(path, force): (String, bool)| {
                removing.set(None);
                desk.run(GIT_INTENTS.remove_worktree, GitRemoveWorktreeArgs { path, force: force.then_some(true) });
            },
        }
    }
}

fn removal_text(worktree: &GitWorktreeItem) -> String {
    let name = worktree.name.clone();
    match (&worktree.branch, worktree.current) {
        _ if worktree.missing => t!("The folder for {name} is already gone. Only its registration in the repository is pruned.", name = name),
        (None, true) => t!(
            "Deletes the folder of the {name} worktree. The branch and commits stay in the repository. You're viewing this worktree, so it switches to the main worktree first.",
            name = name
        ),
        (None, false) => t!("Deletes the folder of the {name} worktree. The branch and commits stay in the repository.", name = name),
        (Some(branch), true) => t!(
            "Deletes the folder of the {name} worktree. The branch ({branch}) and commits stay in the repository. You're viewing this worktree, so it switches to the main worktree first.",
            name = name,
            branch = branch.clone()
        ),
        (Some(branch), false) => {
            t!("Deletes the folder of the {name} worktree. The branch ({branch}) and commits stay in the repository.", name = name, branch = branch.clone())
        }
    }
}

#[component]
fn RemoveWorktreeDialog(worktree: Option<GitWorktreeItem>, on_close: EventHandler<()>, on_confirm: EventHandler<(String, bool)>) -> Element {
    let mut force = use_signal(|| false);
    let missing = worktree.as_ref().is_some_and(|worktree| worktree.missing);
    let path = worktree.as_ref().map(|worktree| worktree.path.clone());
    let text = worktree.as_ref().map(removal_text).unwrap_or_default();
    let close = use_callback(move |()| {
        force.set(false);
        on_close.call(());
    });
    rsx! {
        Dialog {
            open: worktree.is_some(),
            on_close: close,
            title: if missing { t!("Prune worktree") } else { tc!("git", "Delete worktree") },
            actions: rsx! {
                Button { on_click: move |_| close.call(()), {t!("Cancel")} }
                Button {
                    variant: ButtonVariant::Danger,
                    on_click: move |_| {
                        if let Some(path) = path.clone() {
                            on_confirm.call((path, *force.peek()));
                        }
                        force.set(false);
                    },
                    Trash2 { size: 14 }
                    if missing {
                        {t!("Prune")}
                    } else {
                        {t!("Delete")}
                    }
                }
            },
            Text { color: TextColor::Secondary, "{text}" }
            if worktree.is_some() && !missing {
                Toggle { checked: force(), on_change: move |next| force.set(next), label: t!("Delete even with uncommitted changes") }
            }
        }
    }
}

#[component]
fn AddWorktreeDialog(repository: GitRepositoryValue, initial: Option<NewWorktree>, report: Report, on_close: EventHandler<()>) -> Element {
    let desk = use_desk(report);
    let mut name = use_signal(String::new);
    let mut branch = use_signal(String::new);
    let mut parent = use_signal(|| None::<String>);
    let mut pending = use_signal(|| false);
    use_seed(initial.clone(), |initial| {
        if let Some(initial) = initial {
            name.set(initial.name.clone());
            branch.set(initial.branch.clone());
            parent.set(None);
        }
    });
    let args = some_trimmed(&name.read()).map(|name| GitAddWorktreeArgs { name, branch: some_trimmed(&branch.read()), parent: parent() });
    let preview = use_query_with::<GitWorktreePreview>(GIT_INTENTS.preview_worktree, args.clone().filter(|_| initial.is_some()), repository.head.clone());
    let plan = preview.data();
    let blocked = plan.as_ref().and_then(|plan| plan.blocked.clone());
    let valid = args.filter(|_| plan.is_some() && blocked.is_none() && !preview.loading());
    let is_valid = valid.is_some();
    let submit = use_callback(move |()| {
        let Some(args) = valid.clone().filter(|_| !*pending.peek()) else { return };
        pending.set(true);
        desk.ask(GIT_INTENTS.add_worktree, args, Some(GIT_INTENTS.add_worktree), move |answer: Result<Value>| {
            match answer {
                Ok(_) => on_close.call(()),
                Err(failure) => report.error(failure.message()),
            }
            put(pending, false);
        });
    });
    let on_key_down = use_callback(move |event: KeyboardEvent| {
        if is_submit(&event) {
            submit.call(());
        }
    });
    let hint = plan.as_ref().map(|plan| blocked.clone().unwrap_or_else(|| plan.hint.clone())).unwrap_or_default();
    let branch_placeholder = plan.as_ref().map_or_else(|| t!("Branch name"), |plan| t!("Leave empty for {branch}", branch = plan.branch.clone()));
    let home = repository.worktree_home;
    let location = plan.map_or_else(|| format!("{}/…", parent().unwrap_or(home.location)), |plan| plan.location);
    let shell = shell::bridge();
    let has_shell = shell.is_some();
    let choose = use_callback(move |()| {
        if let Some(shell) = &shell {
            let from = parent.peek().clone().unwrap_or_else(|| home.path.clone());
            choose_into(shell, Some(from), parent);
        }
    });
    rsx! {
        Dialog {
            open: initial.is_some(),
            on_close,
            title: t!("New worktree"),
            width: 480.0,
            actions: rsx! {
                Button { on_click: move |_| on_close.call(()), {t!("Cancel")} }
                Button { variant: ButtonVariant::Primary, disabled: !is_valid, pending: pending(), on_click: move |_| submit.call(()), {t!("Create worktree")} }
            },
            Field { label: t!("Name"),
                TextField { auto_focus: true, placeholder: t!("Worktree name"), value: name(), on_change: move |next| name.set(next), on_key_down }
            }
            Field { label: t!("Branch"), hint: rsx! { "{hint}" },
                TextField { placeholder: branch_placeholder, value: branch(), on_change: move |next| branch.set(next), on_key_down }
            }
            PlannedPath { location, blocked: blocked.is_some(), on_change: has_shell.then_some(choose) }
        }
    }
}

#[component]
pub fn RemoteButton(repository: GitRepositoryValue, report: Report) -> Element {
    let desk = use_desk(report);
    let mut forcing = use_signal(|| false);
    let remote = repository.remote;
    let (kind, ahead, behind) = (remote.kind, remote.ahead, remote.behind);
    let is_busy = repository.busy.is_some();
    let icon = match kind {
        _ if is_busy => rsx! { Spinner { size: 14 } },
        GitRemoteActionKind::Pull => rsx! { ArrowDown { size: 16 } },
        GitRemoteActionKind::Push => rsx! { ArrowUp { size: 16 } },
        GitRemoteActionKind::Publish => rsx! { UploadCloud { size: 16 } },
        GitRemoteActionKind::None => rsx! { CloudOff { size: 16 } },
        GitRemoteActionKind::Fetch => rsx! { RefreshCw { size: 16 } },
    };
    let mut more = vec![MenuItem::new(t!("Fetch"), move || desk.act_plain(GIT_INTENTS.fetch))];
    if behind > 0 {
        more.push(MenuItem::new(t!("Pull"), move || desk.act_plain(GIT_INTENTS.pull)));
    }
    if ahead > 0 && kind != GitRemoteActionKind::Push {
        more.push(MenuItem::new(t!("Push"), move || desk.act_plain(GIT_INTENTS.push)));
    }
    if remote.diverged {
        more.push(MenuItem::new(t!("Force push…"), move || forcing.set(true)).danger(true).divider(true));
    }
    let counts = (ahead > 0 || behind > 0).then(|| {
        rsx! {
            span { class: "git-tool-counts",
                if behind > 0 {
                    Badge { variant: BadgeVariant::Neutral, label: format!("↓{behind}") }
                }
                if ahead > 0 {
                    Badge { variant: BadgeVariant::Neutral, label: format!("↑{ahead}") }
                }
            }
        }
    });
    rsx! {
        div { class: "git-remote",
            ToolButton {
                class: "git-tool",
                variant: ToolVariant::Secondary,
                size: ButtonSize::Md,
                label: repository.busy.unwrap_or(remote.label),
                tooltip: remote.detail,
                icon,
                is_disabled: is_busy || !remote.enabled,
                on_click: move |_| match kind {
                    GitRemoteActionKind::Fetch => desk.act_plain(GIT_INTENTS.fetch),
                    GitRemoteActionKind::Pull => desk.act_plain(GIT_INTENTS.pull),
                    GitRemoteActionKind::Push | GitRemoteActionKind::Publish => desk.act_plain(GIT_INTENTS.push),
                    GitRemoteActionKind::None => {}
                },
                end_content: counts,
            }
            Menu {
                align: MenuAlign::Right,
                items: more,
                trigger: move |MenuTrigger { open, .. }| rsx! {
                    IconButton { label: t!("Remote menu"), size: Size::Md, disabled: is_busy || kind == GitRemoteActionKind::None, on_click: move |_| open.call(()), ChevronDown { size: 16 } }
                },
            }
            ConfirmDialog {
                open: forcing(),
                title: t!("Force push"),
                confirm_label: t!("Force push"),
                danger: true,
                on_close: move |()| forcing.set(false),
                message: rsx! {
                    {t!("This overwrites commits that exist only on the remote branch. If someone else pushed commits in the meantime, it doesn't push (--force-with-lease).")}
                },
                on_confirm: move |()| desk.act(GIT_INTENTS.push, GitPushArgs { force: Some(true) }, || {}),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use shared_protocol::{GitBranchWorktree, GitRepositoryGitHub};

    use super::*;

    fn branch(name: &str) -> GitBranchItem {
        GitBranchItem { name: name.to_owned(), ..GitBranchItem::default() }
    }

    #[test]
    fn 새_워크트리_이름은_저장소와_브랜치를_잇고_빗금을_바꾼다() {
        let made = NewWorktree::of_branch("soguem", "feature/git/view".to_owned());
        assert_eq!(made, NewWorktree { name: "soguem-feature-git-view".to_owned(), branch: "feature/git/view".to_owned() });
    }

    #[test]
    fn 저장소는_이름과_자리와_깃허브_이름으로_거른다() {
        let git_hub = GitRepositoryGitHub { full_name: "ParkJin0318/soguem".to_owned(), web_url: String::new() };
        let item = GitRepositoryItem { name: "app".to_owned(), location: "~/code/app".to_owned(), git_hub: Some(git_hub), ..GitRepositoryItem::default() };
        for filter in ["APP", "code", "parkjin0318", ""] {
            assert!(matches_filter(&repository_text(&item), filter), "{filter}");
        }
        assert!(!matches_filter(&repository_text(&item), "wiki"));
        assert_eq!(repository_description(&item), "ParkJin0318/soguem");
    }

    #[test]
    fn 브랜치_설명은_있는_것만_잇는다() {
        assert_eq!(branch_description(&branch("main")), None);
        let worktree = GitBranchWorktree { path: "/w".to_owned(), name: "w".to_owned() };
        let used = GitBranchItem { remote_only: true, worktree: Some(worktree), ..branch("a") };
        assert_eq!(branch_description(&used).as_deref(), Some("In use in the w worktree · Only on the remote"));
        assert_eq!(branch_key(&used), "remote:a");
    }
}
