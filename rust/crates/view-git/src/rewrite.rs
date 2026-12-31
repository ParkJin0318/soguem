use std::rc::Rc;

use shared_protocol::{
    GIT_INTENTS, GitBranchItem, GitBranchesArgs, GitBranchesValue, GitChangesChoice, GitCommitMessage, GitRepositoryValue, GitSquashMessageArgs,
};
use ui_base::icons::GitBranch;
use ui_base::prelude::*;
use ui_kit::ui::{Text, TextColor, TextType};
use ui_kit::{Button, ButtonVariant, Dialog, Field, Spinner, TextArea, TextField};

use crate::desk::{is_submit, joined, use_seed};
use crate::dropdown::{PickerGroup, PickerNote, PickerRow, current_icon};
use crate::toolbar::branch_key;

const LISTED_FILES: usize = 8;
const DIALOG_WIDTH: f64 = 520.0;

#[derive(Clone)]
pub struct RewriteJob {
    pub what: Option<String>,
    pub force: Option<String>,
    pub run: Rc<dyn Fn(Option<GitChangesChoice>)>,
}

impl RewriteJob {
    pub fn new(what: Option<String>, force: Option<String>, run: impl Fn(Option<GitChangesChoice>) + 'static) -> Self {
        RewriteJob { what, force, run: Rc::new(run) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Changes,
    Force,
    Run,
}

#[derive(Clone)]
struct Pending {
    step: Step,
    job: RewriteJob,
    stash: bool,
}

pub struct Rewrite {
    pub begin: EventHandler<RewriteJob>,
    pub dialogs: Element,
}

fn stop_at(step: Step, asks_changes: bool, asks_force: bool) -> Step {
    match step {
        Step::Changes if asks_changes => Step::Changes,
        Step::Changes | Step::Force if asks_force => Step::Force,
        _ => Step::Run,
    }
}

pub fn use_rewrite(repository: &GitRepositoryValue) -> Rewrite {
    let mut pending = use_signal(|| None::<Pending>);
    let dirty = !repository.files.is_empty();
    let advance = use_callback(move |Pending { step, job, stash }: Pending| {
        let next = stop_at(step, job.what.is_some() && dirty, job.force.is_some());
        if next != Step::Run {
            pending.set(Some(Pending { step: next, job, stash }));
            return;
        }
        pending.set(None);
        (job.run)(stash.then_some(GitChangesChoice::Stash));
    });
    let begin = use_callback(move |job: RewriteJob| advance.call(Pending { step: Step::Changes, job, stash: false }));
    let resume = move |step: Step, stash: Option<bool>| {
        let now = pending.peek().clone();
        if let Some(now) = now {
            advance.call(Pending { step, stash: stash.unwrap_or(now.stash), job: now.job });
        }
    };
    let mut close = move || pending.set(None);
    let now = pending();
    let step = now.as_ref().map(|now| now.step);
    let what = now.as_ref().and_then(|now| now.job.what.clone()).unwrap_or_default();
    let operation = now.and_then(|now| now.job.force).unwrap_or_default();
    let lower = operation.to_lowercase();
    let can_stash = repository.branch.is_some() && repository.stash.is_none();
    let advice = if can_stash {
        t!("You can stash your changes now and restore them later.")
    } else if repository.branch.is_none() {
        t!("You can't stash changes because you're not on a branch. Commit them first.")
    } else {
        t!("You already have stashed changes, so you can't stash more. Commit first or clean up the stashed changes.")
    };
    let rest = repository.files.len().saturating_sub(LISTED_FILES);
    let dialogs = rsx! {
        Dialog {
            open: step == Some(Step::Changes),
            on_close: move |()| close(),
            title: t!("You have uncommitted changes"),
            actions: rsx! {
                Button { on_click: move |_| close(), {t!("Close")} }
                if can_stash {
                    Button { variant: ButtonVariant::Primary, on_click: move |_| resume(Step::Force, Some(true)), {t!("Stash changes and continue")} }
                }
            },
            Text { color: TextColor::Secondary,
                {t!("You can't {what} while the branch has changes. ", what = what)}
                "{advice}"
            }
            ul { class: "git-dialog-files",
                for file in repository.files.iter().take(LISTED_FILES) {
                    li { key: "{file.path}", class: "truncate", "{file.path}" }
                }
                if rest > 0 {
                    li { {t!("and {filesCount} more", filesCount = rest as i64)} }
                }
            }
        }
        Dialog {
            open: step == Some(Step::Force),
            on_close: move |()| close(),
            title: t!("{operation} will require a force push", operation = operation.clone()),
            actions: rsx! {
                Button { on_click: move |_| close(), {t!("Cancel")} }
                Button { variant: ButtonVariant::Primary, on_click: move |_| resume(Step::Run, None),
                    {t!("Begin {operation}", operation = lower.clone(), operation2 = operation.clone())}
                }
            },
            Text { color: TextColor::Secondary,
                {t!("When the {operation} finishes, you'll force push to update the remote branch. Force pushing changes the history on the remote and can cause problems for others who share this branch. Continue?", operation = lower.clone(), operation2 = operation.clone())}
            }
        }
    };
    Rewrite { begin, dialogs }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CherryTarget {
    pub branch: String,
    pub remote: Option<bool>,
    pub create: Option<bool>,
}

impl CherryTarget {
    fn existing(branch: GitBranchItem) -> Self {
        CherryTarget { remote: branch.remote_only.then_some(true), branch: branch.name, create: None }
    }

    fn new_branch(branch: String) -> Self {
        CherryTarget { branch, remote: None, create: Some(true) }
    }
}

fn is_blocked(branch: &GitBranchItem) -> bool {
    branch.current || branch.worktree.is_some()
}

fn branch_text(branch: &GitBranchItem) -> String {
    joined([
        branch.current.then(|| t!("Current branch")),
        branch.worktree.as_ref().map(|worktree| t!("In use in the {name} worktree", name = worktree.name.clone())),
        branch.remote_only.then(|| t!("Only on the remote")),
        branch.at.as_ref().map(relative_time),
    ])
}

#[component]
pub fn CherryPickDialog(shas: Option<Vec<String>>, repository: GitRepositoryValue, on_close: EventHandler<()>, on_pick: EventHandler<CherryTarget>) -> Element {
    let open = shas.is_some();
    let count = shas.map_or(0, |shas| shas.len()) as i64;
    let mut filter = use_signal(String::new);
    let mut picked = use_signal(|| None::<GitBranchItem>);
    let mut naming = use_signal(|| None::<String>);
    use_seed(open, |open| {
        if *open {
            filter.set(String::new());
            picked.set(None);
            naming.set(None);
        }
    });
    let args = open.then(|| GitBranchesArgs { filter: Some(filter()) });
    let branches = use_query_with::<GitBranchesValue>(GIT_INTENTS.branches, args, (repository.head.clone(), repository.stamp.clone()));
    let typed = naming();
    let is_naming = typed.is_some();
    let name = Some(jskit::text::trim(typed.as_deref().unwrap_or_default()).to_owned()).filter(|name| !name.is_empty());
    let chosen = picked().filter(|branch| !is_blocked(branch));
    let pick_label = match &*picked.read() {
        None => t!("Cherry-pick {count, plural, one {# commit} other {# commits}}", count = count),
        Some(branch) => t!("Cherry-pick {count, plural, one {# commit} other {# commits}} to {name}", count = count, name = branch.name.clone()),
    };
    let error = branches.error();
    let groups = branches.data().map(|value| value.groups);
    let is_waiting = groups.is_none() && error.is_none();
    let submitted = name.clone();
    let list = (!is_naming).then(|| {
        rsx! {
            div { class: "git-dialog-branches", role: "listbox", "aria-label": t!("Branches"),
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
                                label: branch.name.clone(),
                                disabled: is_blocked(&branch),
                                selected: picked.read().as_ref().is_some_and(|picked| branch_key(picked) == branch_key(&branch)),
                                icon: current_icon(branch.current, rsx! { GitBranch { size: 16 } }),
                                description: branch_text(&branch),
                                on_double_click: {
                                    let branch = branch.clone();
                                    move |()| {
                                        if !is_blocked(&branch) {
                                            on_pick.call(CherryTarget::existing(branch.clone()));
                                        }
                                    }
                                },
                                on_pick: move |()| {
                                    if !is_blocked(&branch) {
                                        picked.set(Some(branch.clone()));
                                    }
                                },
                            }
                        }
                    }
                }
            }
        }
    });
    let back_label = if is_naming { t!("Back") } else { t!("Cherry-pick to a new branch") };
    let turn = move |_: MouseEvent| {
        let next = naming.peek().is_none().then(|| jskit::text::trim(&filter.peek()).to_owned());
        naming.set(next);
    };
    rsx! {
        Dialog {
            open,
            on_close,
            title: if is_naming {
                t!("Cherry-pick to a new branch")
            } else {
                t!("Cherry-pick {count, plural, one {# commit} other {# commits}} to a branch", count = count)
            },
            width: if is_naming { DIALOG_WIDTH } else { 460.0 },
            actions: rsx! {
                Button { on_click: turn, "{back_label}" }
                if is_naming {
                    Button {
                        variant: ButtonVariant::Primary,
                        disabled: name.is_none(),
                        on_click: move |_| {
                            if let Some(name) = name.clone() {
                                on_pick.call(CherryTarget::new_branch(name));
                            }
                        },
                        {t!("Create branch and cherry-pick")}
                    }
                } else {
                    span { class: "git-grow" }
                    Button { on_click: move |_| on_close.call(()), {t!("Cancel")} }
                    Button {
                        variant: ButtonVariant::Primary,
                        disabled: chosen.is_none(),
                        on_click: move |_| {
                            if let Some(branch) = chosen.clone() {
                                on_pick.call(CherryTarget::existing(branch));
                            }
                        },
                        "{pick_label}"
                    }
                }
            },
            TextField {
                auto_focus: true,
                placeholder: if is_naming { t!("Branch name") } else { t!("Filter branches") },
                value: typed.unwrap_or_else(|| filter.cloned()),
                on_change: move |next| if naming.peek().is_some() { naming.set(Some(next)) } else { filter.set(next) },
                on_key_down: move |event: KeyboardEvent| {
                    if let Some(name) = submitted.clone().filter(|_| is_submit(&event)) {
                        on_pick.call(CherryTarget::new_branch(name));
                    }
                },
            }
            if is_naming {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary,
                    {t!("Creates a new branch from the default branch and cherry-picks {count, plural, one {# selected commit} other {# selected commits}} onto it.", count = count)}
                }
            }
            {list}
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SquashTarget {
    pub shas: Vec<String>,
    pub onto: String,
}

#[component]
pub fn SquashDialog(target: Option<SquashTarget>, on_close: EventHandler<()>, on_submit: EventHandler<GitCommitMessage>) -> Element {
    let open = target.is_some();
    let count = target.as_ref().map_or(0, |target| target.shas.len()) as i64 + 1;
    let loaded = use_query::<GitCommitMessage>(GIT_INTENTS.squash_message, target.map(|target| GitSquashMessageArgs { shas: target.shas, onto: target.onto }));
    let mut draft = use_signal(|| None::<GitCommitMessage>);
    use_seed(loaded.version(), |_| draft.set(loaded.data()));
    let message = draft().filter(|_| open);
    let ready = message.clone().filter(|message| !jskit::text::trim(&message.summary).is_empty());
    let is_ready = ready.is_some();
    let submit = use_callback(move |()| {
        if let Some(message) = ready.clone() {
            on_submit.call(message);
        }
    });
    let error = loaded.error();
    let is_waiting = message.is_none() && error.is_none();
    let label = t!("Squash {count, plural, one {# commit} other {# commits}}", count = count);
    let hint = message.as_ref().map(|message| message.co_authors.as_ref().map_or(0, Vec::len)).filter(|count| *count > 0).map(|count| {
        rsx! { {t!("Includes {coAuthorsCount, plural, one {# co-author} other {# co-authors}}.", coAuthorsCount = count as i64)} }
    });
    rsx! {
        Dialog {
            open,
            on_close,
            title: label.clone(),
            width: 520.0,
            actions: rsx! {
                Button { on_click: move |_| on_close.call(()), {t!("Cancel")} }
                Button { variant: ButtonVariant::Primary, disabled: !is_ready, on_click: move |_| submit.call(()), "{label}" }
            },
            if let Some(error) = error {
                Text { color: TextColor::Secondary, "{error}" }
            }
            if is_waiting {
                Spinner {}
            }
            if let Some(message) = message {
                Field { label: t!("Summary"),
                    TextField {
                        auto_focus: true,
                        value: message.summary,
                        on_change: move |summary| {
                            if let Some(draft) = draft.write().as_mut() {
                                draft.summary = summary;
                            }
                        },
                        on_key_down: move |event: KeyboardEvent| {
                            if event.modifiers().meta() && is_submit(&event) {
                                submit.call(());
                            }
                        },
                    }
                }
                Field { label: t!("Description"), hint,
                    TextArea {
                        rows: 8,
                        value: message.description,
                        on_change: move |description| {
                            if let Some(draft) = draft.write().as_mut() {
                                draft.description = description;
                            }
                        },
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 바뀐_것이_있으면_먼저_묻고_그다음_강제_푸시를_묻는다() {
        assert_eq!(stop_at(Step::Changes, true, true), Step::Changes);
        assert_eq!(stop_at(Step::Changes, false, true), Step::Force);
        assert_eq!(stop_at(Step::Changes, false, false), Step::Run);
        assert_eq!(stop_at(Step::Force, true, true), Step::Force);
        assert_eq!(stop_at(Step::Force, true, false), Step::Run);
        assert_eq!(stop_at(Step::Run, true, true), Step::Run);
    }

    #[test]
    fn 막힌_브랜치는_지금_브랜치와_워크트리가_쓰는_브랜치다() {
        let branch = GitBranchItem { name: "a".to_owned(), current: true, ..GitBranchItem::default() };
        assert!(is_blocked(&branch));
        assert!(!is_blocked(&GitBranchItem { current: false, ..branch.clone() }));
        assert_eq!(branch_text(&branch), "Current branch");
    }
}
