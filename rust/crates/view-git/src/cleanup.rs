use std::collections::{HashMap, HashSet};

use serde::Serialize;
use shared_protocol::{
    GIT_INTENTS, GitBusyAction, GitCleanupBranch, GitCleanupBranchesArgs, GitCleanupStash, GitCleanupStashesArgs, GitCleanupValue, GitCleanupWorktree,
    GitCleanupWorktreeAction, GitPullAllRow, GitPullAllStatus, GitPullAllValue, GitRemoveWorktreeArgs, GitRepositoryValue, NoArgs,
};
use ui_base::icons::{AlertCircle, Check, CircleMinus, CircleSlash, FolderTree, GitBranch, Package, RefreshCw};
use ui_base::prelude::*;
use ui_kit::ui::{Badge, BadgeVariant, CheckboxInput, CheckboxValue, ControlSize, Item, ItemDensity, Text, TextColor, TextType, TextWeight};
use ui_kit::{Button, ButtonVariant, ConfirmDialog, Dialog, Empty, Size, Spinner};

use crate::desk::{Desk, Report, joined, use_desk, use_seed};

#[derive(Clone, PartialEq)]
enum Confirm {
    Force { names: Vec<String>, forced: Vec<String> },
    Stashes(Vec<String>),
    Worktree(GitCleanupWorktree),
}

fn is_checked(branch: &GitCleanupBranch, picked: &HashMap<String, bool>) -> bool {
    !branch.kept && picked.get(&branch.name).copied().unwrap_or(branch.checked)
}

fn chosen_branches(value: &GitCleanupValue, picked: &HashMap<String, bool>) -> (Vec<String>, Vec<String>) {
    let chosen = || value.branch_groups.iter().flat_map(|group| &group.branches).filter(|branch| is_checked(branch, picked));
    (chosen().map(|branch| branch.name.clone()).collect(), chosen().filter(|branch| branch.force).map(|branch| branch.name.clone()).collect())
}

fn all_checked(chosen: usize, count: usize) -> CheckboxValue {
    match chosen {
        0 => CheckboxValue::Off,
        _ if chosen == count => CheckboxValue::On,
        _ => CheckboxValue::Indeterminate,
    }
}

fn branch_text(branch: &GitCleanupBranch) -> String {
    joined([Some(branch.detail.clone()), branch.at.as_ref().map(relative_time)])
}

fn stash_text(stash: &GitCleanupStash) -> String {
    joined([
        Some(stash.branch.clone().unwrap_or_else(|| t!("Detached HEAD"))),
        Some(stash.name.clone()),
        Some(relative_time(&stash.at)),
        stash.current.then(|| t!("Stash on the current branch")),
    ])
}

fn settle(desk: Desk, cleanup: Query<GitCleanupValue>, name: &str, args: impl Serialize) {
    desk.act(name, args, ScopeHandle::current().once(move || cleanup.refetch()));
}

#[component]
pub fn CleanupDialog(open: bool, repository: GitRepositoryValue, report: Report, on_close: EventHandler<()>) -> Element {
    let desk = use_desk(report);
    let deps = (repository.head.clone(), repository.stamp.clone(), repository.remote.detail.clone());
    let cleanup = use_query_with::<GitCleanupValue>(GIT_INTENTS.cleanup, open.then_some(NoArgs), deps);
    let mut picked = use_signal(HashMap::<String, bool>::new);
    let mut stashes = use_signal(HashSet::<String>::new);
    let mut confirm = use_signal(|| None::<Confirm>);
    use_seed(open, |open| {
        if *open {
            picked.set(HashMap::new());
            stashes.set(HashSet::new());
        }
    });
    let value = cleanup.data();
    let busy = repository.busy.is_some();
    let delete_branches = use_callback(move |(names, forced): (Vec<String>, Vec<String>)| {
        picked.set(HashMap::new());
        let args = GitCleanupBranchesArgs { names, force: (!forced.is_empty()).then_some(forced) };
        settle(desk, cleanup, GIT_INTENTS.cleanup_branches, args);
    });
    let (chosen, forced) = value.as_ref().map(|value| chosen_branches(value, &picked.read())).unwrap_or_default();
    let chosen_count = chosen.len();
    let on_delete_branches = move |_| {
        if forced.is_empty() {
            delete_branches.call((chosen.clone(), Vec::new()));
        } else {
            confirm.set(Some(Confirm::Force { names: chosen.clone(), forced: forced.clone() }));
        }
    };
    let chosen_stashes: Vec<String> =
        value.iter().flat_map(|value| &value.stashes).map(|stash| &stash.sha).filter(|sha| stashes.read().contains(*sha)).cloned().collect();
    let chosen_stash_count = chosen_stashes.len();
    let stash_shas: Vec<String> = value.iter().flat_map(|value| &value.stashes).map(|stash| stash.sha.clone()).collect();
    let base = value.as_ref().and_then(|value| value.base.clone());

    let asked = confirm();
    let (is_force, is_stashes, is_worktree) =
        (matches!(asked, Some(Confirm::Force { .. })), matches!(asked, Some(Confirm::Stashes(_))), matches!(asked, Some(Confirm::Worktree(_))));
    let force_text = match &asked {
        Some(Confirm::Force { forced, .. }) => t!(
            "{forced} {forcedCount, plural, one {has} other {have}} commits that aren't on {base}. Deleting can lose those commits (git branch -D).",
            forced = forced.join(", "),
            forcedCount = forced.len() as i64,
            base = base.unwrap_or_else(|| tc!("git", "the default branch"))
        ),
        _ => String::new(),
    };
    let stashes_text = match &asked {
        Some(Confirm::Stashes(shas)) => {
            t!("Discards {shasCount, plural, one {# stash} other {# stashes}}. You can't undo this.", shasCount = shas.len() as i64)
        }
        _ => String::new(),
    };
    let worktree_text = match &asked {
        Some(Confirm::Worktree(worktree)) => t!(
            "Deletes the folder of the {name} worktree. Branches and commits stay in the repository. It won't be deleted if it has uncommitted changes.",
            name = worktree.name.clone()
        ),
        _ => String::new(),
    };
    let on_confirm = use_callback(move |()| match asked.clone() {
        Some(Confirm::Force { names, forced }) => delete_branches.call((names, forced)),
        Some(Confirm::Stashes(shas)) => {
            stashes.set(HashSet::new());
            settle(desk, cleanup, GIT_INTENTS.cleanup_stashes, GitCleanupStashesArgs { shas });
        }
        Some(Confirm::Worktree(worktree)) => settle(desk, cleanup, GIT_INTENTS.remove_worktree, GitRemoveWorktreeArgs { path: worktree.path, force: None }),
        None => {}
    });
    let on_refuse = use_callback(move |()| confirm.set(None));

    let error = cleanup.error();
    let is_waiting = value.is_none() && error.is_none();
    rsx! {
        Dialog {
            open,
            on_close,
            title: t!("Clean up"),
            width: 600.0,
            actions: rsx! { Button { on_click: move |_| on_close.call(()), {t!("Close")} } },
            if let Some(error) = error {
                Text { color: TextColor::Secondary, "{error}" }
            }
            if is_waiting {
                div { class: "git-center git-pad", Spinner {} }
            }
            if let Some(value) = value {
                div { class: "git-cleanup-head",
                    Text { r#type: TextType::Supporting, color: TextColor::Secondary, class: "git-grow", "{value.base_label}" }
                    if value.can_fetch {
                        Button {
                            size: Size::Sm,
                            disabled: busy,
                            pending: repository.busy_action == Some(GitBusyAction::Fetch),
                            on_click: move |_| settle(desk, cleanup, GIT_INTENTS.fetch, NoArgs),
                            RefreshCw { size: 14 }
                            {t!("Fetch and refresh")}
                        }
                    }
                }
                if value.empty {
                    Empty { title: t!("Nothing to clean up."), hint: value.branch_note.clone() }
                }
                if !value.empty {
                    section { class: "git-cleanup-section", "aria-label": t!("Branches"),
                        div { class: "git-cleanup-title",
                            Text { weight: TextWeight::Semibold, class: "git-grow", {t!("Branches")} }
                            Button { size: Size::Sm, variant: ButtonVariant::Danger, disabled: busy || chosen_count == 0, on_click: on_delete_branches,
                                if chosen_count == 0 {
                                    {t!("Choose branches to delete")}
                                } else {
                                    {t!("Delete {chosenCount, plural, one {# branch} other {# branches}}", chosenCount = chosen_count as i64)}
                                }
                            }
                        }
                        Text { r#type: TextType::Supporting, color: TextColor::Secondary, "{value.branch_note}" }
                        if value.branch_groups.is_empty() {
                            Text { r#type: TextType::Supporting, color: TextColor::Secondary, {t!("No branches to delete.")} }
                        }
                        for group in value.branch_groups {
                            div { key: "{group.title}", class: "git-cleanup-group",
                                Text { r#type: TextType::Supporting, weight: TextWeight::Semibold, "{group.title}" }
                                Text { r#type: TextType::Supporting, color: TextColor::Secondary, "{group.detail}" }
                                for branch in group.branches {
                                    CleanupRow {
                                        key: "{branch.name}",
                                        icon: rsx! { GitBranch { size: 14 } },
                                        label: branch.name.clone(),
                                        description: branch_text(&branch),
                                        checked: is_checked(&branch, &picked.read()),
                                        disabled: branch.kept || busy,
                                        mark: (branch.force && !branch.kept).then(|| rsx! {
                                            span { class: "ui-chip", "data-tone": "warning-muted", span { class: "truncate", {t!("Not merged")} } }
                                        }),
                                        on_change: move |next| {
                                            picked.write().insert(branch.name.clone(), next);
                                        },
                                    }
                                }
                            }
                        }
                    }
                }
                if !value.stashes.is_empty() {
                    section { class: "git-cleanup-section", "aria-label": t!("Stashed changes"),
                        div { class: "git-cleanup-title",
                            CheckboxInput {
                                size: ControlSize::Sm,
                                label: t!("Select all stashed changes"),
                                is_label_hidden: true,
                                is_disabled: busy,
                                value: all_checked(chosen_stash_count, value.stashes.len()),
                                on_change: move |_| {
                                    let all = chosen_stash_count == stash_shas.len();
                                    stashes.set(if all { HashSet::new() } else { stash_shas.iter().cloned().collect() });
                                },
                            }
                            Text { weight: TextWeight::Semibold, class: "git-grow", {t!("Stashed changes")} }
                            Button {
                                size: Size::Sm,
                                variant: ButtonVariant::Danger,
                                disabled: busy || chosen_stash_count == 0,
                                on_click: move |_| confirm.set(Some(Confirm::Stashes(chosen_stashes.clone()))),
                                if chosen_stash_count == 0 {
                                    {t!("Choose stashes to discard")}
                                } else {
                                    {t!("Discard {chosenStashesCount, plural, one {# stash} other {# stashes}}", chosenStashesCount = chosen_stash_count as i64)}
                                }
                            }
                        }
                        for stash in value.stashes {
                            CleanupRow {
                                key: "{stash.sha}",
                                icon: rsx! { Package { size: 14 } },
                                label: stash.message.clone(),
                                description: stash_text(&stash),
                                checked: stashes.read().contains(&stash.sha),
                                disabled: busy,
                                mark: stash.desktop.then(|| rsx! { Badge { variant: BadgeVariant::Neutral, label: "GitHub Desktop" } }),
                                on_change: move |next| {
                                    if next {
                                        stashes.write().insert(stash.sha.clone());
                                    } else {
                                        stashes.write().remove(&stash.sha);
                                    }
                                },
                            }
                        }
                    }
                }
                if !value.worktrees.is_empty() {
                    section { class: "git-cleanup-section", "aria-label": "worktree",
                        div { class: "git-cleanup-title", Text { weight: TextWeight::Semibold, class: "git-grow", "worktree" } }
                        for worktree in value.worktrees {
                            WorktreeRow {
                                key: "{worktree.path}",
                                busy,
                                on_prune: move |()| settle(desk, cleanup, GIT_INTENTS.prune_worktrees, NoArgs),
                                on_remove: move |worktree| confirm.set(Some(Confirm::Worktree(worktree))),
                                worktree,
                            }
                        }
                    }
                }
            }
        }
        ConfirmDialog {
            open: is_force,
            title: t!("Delete unmerged branches too"),
            confirm_label: t!("Force delete"),
            danger: true,
            on_close: on_refuse,
            message: rsx! { "{force_text}" },
            on_confirm,
        }
        ConfirmDialog {
            open: is_stashes,
            title: t!("Discard stashed changes"),
            confirm_label: t!("Discard"),
            danger: true,
            on_close: on_refuse,
            message: rsx! { "{stashes_text}" },
            on_confirm,
        }
        ConfirmDialog {
            open: is_worktree,
            title: tc!("git", "Delete worktree"),
            confirm_label: t!("Delete"),
            danger: true,
            on_close: on_refuse,
            message: rsx! { "{worktree_text}" },
            on_confirm,
        }
    }
}

#[component]
fn WorktreeRow(worktree: GitCleanupWorktree, busy: bool, on_prune: EventHandler<()>, on_remove: EventHandler<GitCleanupWorktree>) -> Element {
    let title = worktree.locked.clone().unwrap_or_else(|| worktree.location.clone());
    let prunes = worktree.action == GitCleanupWorktreeAction::Prune;
    let description = format!("{} {title}", worktree.detail);
    rsx! {
        Item {
            r#as: "div",
            density: ItemDensity::Compact,
            class: "git-cleanup-row",
            title,
            start_content: rsx! { span { class: "git-picker-icon", FolderTree { size: 14 } } },
            label: rsx! { "{worktree.name} · {worktree.description}" },
            description: rsx! { "{description}" },
            end_content: rsx! {
                Button {
                    size: Size::Sm,
                    disabled: busy || worktree.locked.is_some(),
                    on_click: move |_| if prunes { on_prune.call(()) } else { on_remove.call(worktree.clone()) },
                    if prunes {
                        {t!("Prune")}
                    } else {
                        {t!("Delete…")}
                    }
                }
            },
        }
    }
}

#[component]
fn CleanupRow(
    icon: Element,
    label: String,
    description: String,
    checked: bool,
    disabled: bool,
    mark: Option<Element>,
    on_change: EventHandler<bool>,
) -> Element {
    rsx! {
        Item {
            r#as: "div",
            density: ItemDensity::Compact,
            class: "git-cleanup-row",
            is_disabled: disabled,
            label: rsx! { "{label}" },
            description: rsx! { "{description}" },
            on_click: move |_| {
                if !disabled {
                    on_change.call(!checked);
                }
            },
            start_content: rsx! {
                span { class: "git-cleanup-start", onclick: move |event| event.halt(),
                    CheckboxInput { size: ControlSize::Sm, label: label.clone(), is_label_hidden: true, is_disabled: disabled, value: checked, on_change: move |_| on_change.call(!checked) }
                    span { class: "git-picker-icon", {icon} }
                }
            },
            end_content: mark,
        }
    }
}

#[component]
pub fn PullAllDialog(open: bool, value: Option<GitPullAllValue>, on_close: EventHandler<()>) -> Element {
    rsx! {
        Dialog {
            open,
            on_close,
            title: t!("Pull all repositories"),
            width: 560.0,
            actions: rsx! { Button { on_click: move |_| on_close.call(()), {t!("Close")} } },
            if let Some(value) = value {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, "{value.title}" }
                div { class: "git-cleanup-section", role: "list", "aria-label": t!("Repositories"),
                    for row in value.rows {
                        PullRow { key: "{row.id}", row }
                    }
                }
            } else {
                div { class: "git-center git-pad", Spinner {} }
            }
        }
    }
}

#[component]
fn PullRow(row: GitPullAllRow) -> Element {
    let icon = match row.status {
        GitPullAllStatus::Waiting => rsx! { CircleMinus { size: 14 } },
        GitPullAllStatus::Running => rsx! { Spinner { size: 14 } },
        GitPullAllStatus::Updated | GitPullAllStatus::Current => rsx! { Check { size: 14 } },
        GitPullAllStatus::Skipped => rsx! { CircleSlash { size: 14 } },
        GitPullAllStatus::Failed => rsx! { AlertCircle { size: 14 } },
    };
    let (title, description) = match &row.detail {
        None => (row.location.clone(), row.label.clone()),
        Some(detail) => (format!("{}\n{detail}", row.location), format!("{} · {detail}", row.label)),
    };
    rsx! {
        Item {
            r#as: "div",
            role: "listitem",
            density: ItemDensity::Compact,
            class: "git-cleanup-row",
            title,
            start_content: rsx! { span { class: "git-pull-icon", "data-status": "{row.status}", {icon} } },
            label: rsx! { "{row.name}" },
            description: rsx! { "{description}" },
        }
    }
}

#[cfg(test)]
mod tests {
    use shared_protocol::GitCleanupBranchGroup;

    use super::*;

    fn branch(name: &str, checked: bool, force: bool, kept: bool) -> GitCleanupBranch {
        GitCleanupBranch { name: name.to_owned(), checked, force, kept, ..GitCleanupBranch::default() }
    }

    #[test]
    fn 지울_브랜치는_고른_것과_기본값을_합치고_남길_것은_뺀다() {
        let group = GitCleanupBranchGroup {
            branches: vec![branch("a", true, false, false), branch("b", false, true, false), branch("c", true, true, true)],
            ..Default::default()
        };
        let value = GitCleanupValue { branch_groups: vec![group], ..GitCleanupValue::default() };
        assert_eq!(chosen_branches(&value, &HashMap::new()), (vec!["a".to_owned()], Vec::new()));
        let picked = HashMap::from([("a".to_owned(), false), ("b".to_owned(), true), ("c".to_owned(), true)]);
        assert_eq!(chosen_branches(&value, &picked), (vec!["b".to_owned()], vec!["b".to_owned()]));
    }

    #[test]
    fn 전체_고름은_일부면_사잇값이다() {
        assert_eq!([all_checked(0, 2), all_checked(1, 2), all_checked(2, 2)], [CheckboxValue::Off, CheckboxValue::Indeterminate, CheckboxValue::On]);
    }
}
