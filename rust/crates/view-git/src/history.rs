use std::rc::Rc;

use jskit::time;
use shared_protocol::{
    GIT_INTENTS, GitCherryPickArgs, GitCommitDetailValue, GitCommitFile, GitCommitItem, GitCommitMessage, GitCommitRangeArgs, GitCommitRangeValue,
    GitCreateBranchArgs, GitCreateTagArgs, GitDeleteTagArgs, GitDiffArgs, GitDiffSource, GitHistoryArgs, GitHistoryValue, GitIdentity, GitRemoteActionKind,
    GitReorderArgs, GitRepositoryValue, GitShaArgs, GitSquashArgs, NoArgs,
};
use ui_base::icons::{ArrowUp, ChevronDown, MoreHorizontal, Tag};
use ui_base::prelude::*;
use ui_kit::ui::{
    AvatarSize, Badge, BadgeVariant, Banner, BannerContainer, BannerStatus, Code, ContainerRevealOptions, ContentRevealOptions, Heading, InkColor, Item,
    ItemDensity, Link, MetadataList, MetadataListItem, Text, TextColor, TextLook, TextType, Timestamp, TimestampFormat, use_container_reveal,
};
use ui_kit::{
    Button, ButtonVariant, ConfirmDialog, ContextMenu, ContextMenuAt, CopyButton, Empty, IconButton, InlineError, MenuItem, ScrollAlign, Size, Spinner,
    VirtualItem, VirtualList, write_clipboard,
};
use wasm_bindgen::JsCast;

use crate::desk::{Report, open_page, put, use_desk, use_seed};
use crate::diff::{DiffPane, DiffView, use_git_diff};
use crate::dropdown::HOVER_INTENT_MS;
use crate::parts::{AvatarStack, FileName, PersonAvatar, RichText, STACKED, StatusMark, is_menu_key, pressed_step, use_list_keys};
use crate::rewrite::{CherryPickDialog, CherryTarget, RewriteJob, SquashDialog, SquashTarget, use_rewrite};
use crate::toolbar::NameDialog;
use crate::workbench::{EntryPane, Workbench};

const ROW_HEIGHT: f64 = 48.0;
const BODY_LINES: usize = 6;
const BODY_LENGTH: usize = 480;

#[derive(Clone, Debug, PartialEq)]
enum Row {
    Commit(Box<GitCommitItem>),
    More,
}

#[derive(Clone, Debug, PartialEq)]
struct Reorder {
    shas: Vec<String>,
    at: usize,
}

#[derive(Clone, PartialEq)]
struct CommitMenu {
    at: ContextMenuAt,
    commit: GitCommitItem,
}

fn index_of(commits: &[GitCommitItem], sha: &str) -> Option<usize> {
    commits.iter().position(|commit| commit.sha == sha)
}

fn in_list(commits: &[GitCommitItem], shas: &[String]) -> Vec<String> {
    commits.iter().map(|commit| &commit.sha).filter(|sha| shas.contains(sha)).cloned().collect()
}

fn pick_range(commits: &[GitCommitItem], anchor: &str, sha: &str) -> Option<Vec<String>> {
    let (from, to) = index_of(commits, anchor).zip(index_of(commits, sha))?;
    Some(commits[from.min(to)..=from.max(to)].iter().map(|commit| commit.sha.clone()).collect())
}

fn pick_toggle(commits: &[GitCommitItem], selected: &[String], sha: &str) -> Option<Vec<String>> {
    let next: Vec<String> = if selected.iter().any(|one| one == sha) {
        selected.iter().filter(|one| *one != sha).cloned().collect()
    } else {
        selected.iter().cloned().chain([sha.to_owned()]).collect()
    };
    (!next.is_empty()).then(|| in_list(commits, &next))
}

#[derive(Clone, Debug, PartialEq)]
struct Pick {
    selected: Option<Vec<String>>,
    anchors: bool,
    opens: bool,
}

fn pick(commits: &[GitCommitItem], selected: &[String], anchor: Option<&str>, sha: &str, meta: bool, shift: bool) -> Pick {
    if let Some(range) = anchor.filter(|_| shift).and_then(|anchor| pick_range(commits, anchor, sha)) {
        return Pick { selected: Some(range), anchors: false, opens: false };
    }
    if meta {
        return Pick { selected: pick_toggle(commits, selected, sha), anchors: true, opens: false };
    }
    Pick { selected: Some(vec![sha.to_owned()]), anchors: true, opens: true }
}

#[derive(Clone, Debug, PartialEq)]
struct Landing {
    before: Option<String>,
    is_forced: bool,
}

fn landing(repository: &GitRepositoryValue, commits: &[GitCommitItem], moving: &Reorder) -> Option<Landing> {
    if is_same_order(commits, moving) {
        return None;
    }
    let before = match moving.at.checked_sub(1) {
        Some(at) => Some(commits.get(at)?.sha.clone()),
        None => None,
    };
    let touched: Vec<String> = moving.shas.iter().cloned().chain(before.clone()).collect();
    Some(Landing { is_forced: rewrites_pushed(repository, commits, &touched), before })
}

fn is_same_order(commits: &[GitCommitItem], reorder: &Reorder) -> bool {
    let rows: Vec<Option<usize>> = reorder.shas.iter().map(|sha| index_of(commits, sha)).collect();
    let Some((Some(first), Some(last))) = rows.first().copied().zip(rows.last().copied()) else { return false };
    rows.iter().enumerate().all(|(index, row)| *row == Some(first + index)) && (first..=last + 1).contains(&reorder.at)
}

fn rewrites_pushed(repository: &GitRepositoryValue, commits: &[GitCommitItem], shas: &[String]) -> bool {
    !matches!(repository.remote.kind, GitRemoteActionKind::None | GitRemoteActionKind::Publish)
        && commits.iter().any(|commit| !commit.local && shas.contains(&commit.sha))
}

fn is_long(body: &str) -> bool {
    body.split('\n').count() > BODY_LINES || jskit::text::len(body) > BODY_LENGTH
}

fn avatar_slots(commits: &[GitCommitItem]) -> usize {
    commits.iter().map(|commit| commit.people.len()).max().unwrap_or(1).clamp(1, STACKED)
}

fn insert_mark(reorder: Option<&Reorder>, index: usize, count: usize) -> Option<&'static str> {
    let at = reorder?.at;
    if at == index {
        Some("before")
    } else if at == count && index + 1 == count {
        Some("after")
    } else {
        None
    }
}

fn stepped(at: usize, is_up: bool, count: usize) -> usize {
    if is_up { at.saturating_sub(1) } else { (at + 1).min(count) }
}

fn focused_sha(selected: &[String], anchor: Option<&str>) -> Option<String> {
    anchor.filter(|anchor| selected.iter().any(|sha| sha == anchor)).map(str::to_owned).or_else(|| selected.first().cloned())
}

fn squash_args(target: SquashTarget, message: GitCommitMessage) -> GitSquashArgs {
    let people: Vec<GitIdentity> = message.co_authors.into_iter().flatten().map(|person| GitIdentity { avatar: None, ..person }).collect();
    GitSquashArgs {
        shas: target.shas,
        onto: target.onto,
        summary: message.summary,
        description: message.description,
        co_authors: (!people.is_empty()).then_some(people),
        changes: None,
    }
}

#[component]
pub fn HistorySidebar(
    repository: ReadSignal<GitRepositoryValue>,
    selected: ReadSignal<Vec<String>>,
    on_select: EventHandler<Vec<String>>,
    on_open: EventHandler<()>,
    on_amend: EventHandler<(String, GitCommitMessage)>,
    on_undone: EventHandler<(String, GitCommitMessage)>,
    on_reset: EventHandler<()>,
    drawn_at: i64,
    report: Report,
) -> Element {
    let desk = use_desk(report);
    let now = repository.read();
    let first =
        use_query_with::<GitHistoryValue>(GIT_INTENTS.history, Some(GitHistoryArgs { skip: Some(0) }), (now.head.clone(), now.remote.ahead, now.stamp.clone()));
    let mut extra = use_signal(|| None::<GitHistoryValue>);
    let mut loading = use_signal(|| false);
    let mut menu = use_signal(|| None::<CommitMenu>);
    let mut branch_from = use_signal(|| None::<GitCommitItem>);
    let mut tag_on = use_signal(|| None::<GitCommitItem>);
    let mut untag = use_signal(|| None::<String>);
    let mut reset_to = use_signal(|| None::<GitCommitItem>);
    let mut undoing = use_signal(|| None::<GitCommitItem>);
    let mut checking_out = use_signal(|| None::<GitCommitItem>);
    let mut cherry = use_signal(|| None::<Vec<String>>);
    let mut squashing = use_signal(|| None::<SquashTarget>);
    let mut reorder = use_signal(|| None::<Reorder>);
    let mut reveal = use_signal(|| None::<i64>);
    let mut anchor = use_hook(|| CopyValue::new(None::<String>));
    let listbox = use_element();
    let rewrite = use_rewrite(&now);
    use_seed(first.version(), |_| {
        extra.set(None);
        reorder.set(None);
    });
    let commits = use_memo(move || {
        let mut commits = first.with(|value| value.map(|value| value.commits.clone()).unwrap_or_default());
        commits.extend(extra.read().iter().flat_map(|page| page.commits.iter().cloned()));
        Rc::new(commits)
    });
    let rows = use_memo(move || {
        let more = extra.read().as_ref().map_or_else(|| first.with(|value| value.is_some_and(|value| value.more)), |page| page.more);
        let commits = commits.read();
        Rc::new(commits.iter().map(|commit| Row::Commit(Box::new(commit.clone()))).chain(more.then_some(Row::More)).collect::<Vec<_>>())
    });
    use_effect(move || {
        let commits = commits.read();
        let selected = selected.read();
        if let Some(first) = commits.first().filter(|_| !commits.iter().any(|commit| selected.contains(&commit.sha))) {
            on_select.call(vec![first.sha.clone()]);
        }
    });

    let mut scroll_to = move |index: Option<i64>| {
        if *reveal.peek() != index {
            reveal.set(index);
        }
    };
    let load_more = use_callback(move |()| {
        loading.set(true);
        let skip = commits.peek().len() as i64;
        desk.ask(GIT_INTENTS.history, GitHistoryArgs { skip: Some(skip) }, None, move |page: Result<GitHistoryValue>| {
            match page {
                Ok(page) => {
                    let mut listed = extra.try_peek().ok().and_then(|extra| extra.as_ref().map(|extra| extra.commits.clone())).unwrap_or_default();
                    listed.extend(page.commits);
                    put(extra, Some(GitHistoryValue { commits: listed, more: page.more }));
                }
                Err(failure) => report.error(failure.message()),
            }
            put(loading, false);
        });
    });
    let begin = rewrite.begin;
    let amend = move |local: bool| {
        let repository = repository.peek();
        let Some(message) = repository.last_commit.as_ref().map(|commit| commit.message.clone()) else { return };
        let id = repository.id.clone();
        begin.call(RewriteJob::new(None, (!local).then(|| t!("Amend")), move |_| on_amend.call((id.clone(), message.clone()))));
    };
    let undo = move || {
        let id = repository.peek().id.clone();
        desk.then(GIT_INTENTS.undo_commit, NoArgs, move |message: GitCommitMessage| on_undone.call((id, message)));
    };
    let reset = move |sha: String| desk.act(GIT_INTENTS.reset, GitShaArgs { sha }, move || on_reset.call(()));
    let mut start_reorder = move |shas: Vec<String>| {
        let commits = commits.peek().clone();
        let moving = in_list(&commits, &shas);
        if let Some(at) = moving.first().and_then(|sha| index_of(&commits, sha)) {
            reorder.set(Some(Reorder { shas: moving, at }));
            listbox.focus();
        }
    };
    let mut confirm_reorder = move || {
        let Some(moving) = reorder.peek().clone() else { return };
        reorder.set(None);
        let Some(Landing { before, is_forced }) = landing(&repository.peek(), &commits.peek(), &moving) else { return };
        let force = is_forced.then(|| t!("Reorder"));
        begin.call(RewriteJob::new(Some(t!("reorder commits")), force, move |changes| {
            desk.act(GIT_INTENTS.reorder, GitReorderArgs { shas: moving.shas.clone(), before: before.clone(), changes }, || {});
        }));
    };
    let on_cherry_pick = move |target: CherryTarget| {
        let shas = cherry.peek().clone().unwrap_or_default();
        cherry.set(None);
        begin.call(RewriteJob::new(Some(t!("cherry-pick")), None, move |changes| {
            let target = target.clone();
            desk.act(
                GIT_INTENTS.cherry_pick,
                GitCherryPickArgs { shas: shas.clone(), branch: target.branch, remote: target.remote, create: target.create, changes },
                || {},
            );
        }));
    };
    let on_squash = move |message: GitCommitMessage| {
        let Some(target) = squashing.peek().clone() else { return };
        squashing.set(None);
        let touched: Vec<String> = target.shas.iter().chain([&target.onto]).cloned().collect();
        let force = rewrites_pushed(&repository.peek(), &commits.peek(), &touched).then(|| t!("Squash"));
        let args = squash_args(target, message);
        begin.call(RewriteJob::new(Some(t!("squash commits")), force, move |changes| {
            desk.act(GIT_INTENTS.squash, GitSquashArgs { changes, ..args.clone() }, || {});
        }));
    };

    let locked = now.busy.is_some() || now.conflict.is_some();
    let can_rewrite = !locked && now.branch.is_some();
    let dirty = !now.files.is_empty();
    let single = move |commit: GitCommitItem| -> Vec<MenuItem> {
        let sha = commit.sha.clone();
        let (is_local, is_merge) = (commit.local, commit.merge);
        let mut items = Vec::new();
        if commit.head {
            items.push(MenuItem::new(t!("Amend commit…"), move || amend(is_local)).disabled(locked));
        }
        if commit.head && commit.local {
            let undone = commit.clone();
            items.push(MenuItem::new(t!("Undo commit…"), move || if dirty || is_merge { undoing.set(Some(undone.clone())) } else { undo() }).disabled(locked));
        }
        let (target, left, moved, reverted, copied) = (commit.clone(), commit.clone(), sha.clone(), sha.clone(), sha.clone());
        items.push(
            MenuItem::new(t!("Reset to commit…"), move || if dirty { reset_to.set(Some(target.clone())) } else { reset(target.sha.clone()) })
                .disabled(!commit.resettable || locked),
        );
        items.push(MenuItem::new(t!("Checkout commit"), move || checking_out.set(Some(left.clone()))).disabled(commit.head || locked));
        items.push(MenuItem::new(t!("Reorder commit"), move || start_reorder(vec![moved.clone()])).disabled(!can_rewrite));
        items.push(
            MenuItem::new(t!("Revert changes in commit"), move || desk.act(GIT_INTENTS.revert, GitShaArgs { sha: reverted.clone() }, || {})).disabled(locked),
        );
        let (branched, tagged) = (commit.clone(), commit.clone());
        items.push(MenuItem::new(t!("Create branch from commit"), move || branch_from.set(Some(branched.clone()))).divider(true));
        items.push(MenuItem::new(t!("Create tag…"), move || tag_on.set(Some(tagged.clone()))));
        for (index, tag) in commit.tags.iter().enumerate() {
            let removed = tag.clone();
            items.push(
                MenuItem::new(t!("Delete tag {tag}", tag = tag.clone()), move || untag.set(Some(removed.clone())))
                    .divider(index == 0)
                    .disabled(!commit.unpushed_tags.contains(tag)),
            );
        }
        let tags = commit.tags.join(" ");
        items.push(MenuItem::new(t!("Cherry-pick commit…"), move || cherry.set(Some(vec![sha.clone()]))).disabled(locked));
        items.push(MenuItem::new(t!("Copy SHA"), move || write_clipboard(&copied)).divider(true));
        items.push(MenuItem::new(t!("Copy tag"), move || write_clipboard(&tags)).disabled(commit.tags.is_empty()));
        let page = commit.web_url.clone();
        items.push(
            MenuItem::new(t!("View on GitHub"), move || {
                if let Some(page) = &page {
                    open_page(page);
                }
            })
            .disabled(commit.web_url.is_none()),
        );
        items
    };
    let multiple = move |commit: GitCommitItem| -> Vec<MenuItem> {
        let shas = in_list(&commits.read(), &selected.read());
        let count = shas.len() as i64;
        let (picked, squashed, moved) = (shas.clone(), shas.iter().filter(|sha| **sha != commit.sha).cloned().collect::<Vec<_>>(), shas);
        vec![
            MenuItem::new(t!("Cherry-pick {shasCount, plural, one {# commit} other {# commits}}…", shasCount = count), move || {
                cherry.set(Some(picked.clone()))
            })
            .disabled(locked),
            MenuItem::new(t!("Squash {shasCount, plural, one {# commit} other {# commits}}…", shasCount = count), move || {
                squashing.set(Some(SquashTarget { shas: squashed.clone(), onto: commit.sha.clone() }));
            })
            .disabled(!can_rewrite),
            MenuItem::new(t!("Reorder {shasCount, plural, one {# commit} other {# commits}}…", shasCount = count), move || start_reorder(moved.clone()))
                .disabled(!can_rewrite),
        ]
    };
    let (menu_at, menu_items) = match menu() {
        None => (None, Vec::new()),
        Some(CommitMenu { at, commit }) => {
            let is_many = {
                let selected = selected.read();
                selected.len() > 1 && selected.contains(&commit.sha)
            };
            (Some(at), if is_many { multiple(commit) } else { single(commit) })
        }
    };

    let on_pick = use_callback(move |(sha, meta, shift): (String, bool, bool)| {
        if reorder.peek().is_some() {
            confirm_reorder();
            return;
        }
        scroll_to(None);
        let next = pick(&commits.peek(), &selected.peek(), anchor.peek().as_deref(), &sha, meta, shift);
        if next.anchors {
            anchor.set(Some(sha));
        }
        if let Some(next) = next.selected {
            on_select.call(next);
        }
        if next.opens {
            on_open.call(());
        }
    });
    let on_menu = use_callback(move |(commit, at): (GitCommitItem, ContextMenuAt)| {
        if reorder.peek().is_some() {
            return;
        }
        let is_picked = selected.peek().contains(&commit.sha);
        if !is_picked {
            anchor.set(Some(commit.sha.clone()));
            on_select.call(vec![commit.sha.clone()]);
        }
        menu.set(Some(CommitMenu { at, commit }));
    });
    let on_move = use_callback(move |at: usize| {
        let moving = reorder.peek().clone();
        if let Some(moving) = moving.filter(|moving| moving.at != at) {
            reorder.set(Some(Reorder { at, ..moving }));
        }
    });
    let on_key_down = move |event: KeyboardEvent| {
        let commits = commits.peek().clone();
        let key = event.key().to_string();
        let moving = reorder.peek().clone();
        if let Some(moving) = moving {
            match key.as_str() {
                "Escape" => reorder.set(None),
                "Enter" => confirm_reorder(),
                "ArrowUp" | "ArrowDown" => {
                    let at = stepped(moving.at, key == "ArrowUp", commits.len());
                    reorder.set(Some(Reorder { at, ..moving }));
                    scroll_to(Some(at.min(commits.len().saturating_sub(1)) as i64));
                }
                _ => return,
            }
            event.prevent_default();
            return;
        }
        let chosen = selected.peek().clone();
        let focused = focused_sha(&chosen, anchor.peek().as_deref()).and_then(|sha| index_of(&commits, &sha));
        if is_menu_key(&key, event.modifiers().shift()) {
            let row = listbox.element().and_then(|list| list.query_html("[aria-selected=\"true\"]"));
            if let Some((commit, row)) = focused.map(|at| commits[at].clone()).zip(row) {
                event.prevent_default();
                on_menu.call((commit, ContextMenuAt::Button(row.rect())));
            }
            return;
        }
        if key == "Enter" && event.native_target() == listbox.element() && !chosen.is_empty() {
            event.prevent_default();
            on_open.call(());
            return;
        }
        if let Some(next) = pressed_step(&event, focused, commits.len()) {
            event.prevent_default();
            scroll_to(Some(next as i64));
            let sha = commits[next].sha.clone();
            anchor.set(Some(sha.clone()));
            on_select.call(vec![sha]);
        }
    };

    if let Some(error) = first.error() {
        return rsx! { div { class: "git-pad", InlineError { message: error, on_retry: move |()| first.refetch() } } };
    }
    if first.with(|value| value.is_none()) {
        return rsx! { div { class: "git-center", Spinner {} } };
    }
    if commits.read().is_empty() {
        return rsx! { Empty { title: t!("No commits yet."), hint: t!("Commits show up here once you make the first one.") } };
    }

    let render = move |row: VirtualItem<Row>| match &*row {
        Row::More => rsx! {
            div { class: "git-more", Button { size: Size::Sm, pending: loading(), on_click: move |_| load_more.call(()), {t!("Load more")} } }
        },
        Row::Commit(commit) => {
            let moving = reorder.read();
            rsx! {
                CommitRow {
                    commit: (**commit).clone(),
                    index: row.index,
                    picked: selected.read().contains(&commit.sha),
                    active: menu.read().as_ref().is_some_and(|menu| menu.commit.sha == commit.sha),
                    is_reordering: moving.is_some(),
                    is_moving: moving.as_ref().is_some_and(|moving| moving.shas.contains(&commit.sha)),
                    insert: insert_mark(moving.as_ref(), row.index, commits.read().len()),
                    now: time::now_ms().max(drawn_at),
                    on_pick,
                    on_menu,
                    on_move,
                }
            }
        }
    };
    let slots = avatar_slots(&commits.read());
    let is_reordering = reorder.read().is_some();
    let banner = reorder.read().as_ref().map(|moving| {
        let chosen =
            if moving.shas.len() == 1 { t!("the selected commit") } else { t!("the {shasCount} selected commits", shasCount = moving.shas.len() as i64) };
        if moving.at < commits.read().len() {
            t!("Press Enter to move {chosen} above commit #{at}. Press Esc to cancel.", chosen = chosen, at = moving.at as i64 + 1)
        } else {
            t!("Press Enter to move {chosen} below commit #{at}. Press Esc to cancel.", chosen = chosen, at = moving.at as i64)
        }
    });
    let branch_hint = branch_from
        .read()
        .as_ref()
        .map_or_else(String::new, |commit| t!("Creates it from {shortSha} {summary}.", shortSha = commit.short_sha.clone(), summary = commit.summary.clone()));
    let tag_hint = tag_on.read().as_ref().map_or_else(String::new, |commit| {
        t!("Tags {shortSha} {summary}. It goes to the remote with your next push.", shortSha = commit.short_sha.clone(), summary = commit.summary.clone())
    });
    let untag_name = untag().unwrap_or_default();
    let untag_text =
        t!("Delete tag {untag}? It hasn't been pushed to the remote yet, so it won't go up with the next push either.", untag = untag_name.clone());
    let undo_text = match undoing.read().as_ref().map(|commit| commit.merge) {
        None => String::new(),
        Some(true) if dirty => t!(
            "You have changes in progress. Undoing a merge commit can lose some of them. Undoing a merge commit leaves the merged changes in the working tree, and committing them again makes an entirely new commit. Because the merge commit goes away, commits from the merged branch can disappear from this branch. Continue anyway?"
        ),
        Some(true) => t!(
            "Undoing a merge commit leaves the merged changes in the working tree, and committing them again makes an entirely new commit. Because the merge commit goes away, commits from the merged branch can disappear from this branch. Continue anyway?"
        ),
        Some(false) => t!("You have changes in progress. Undoing the commit can lose some of them. Continue anyway?"),
    };
    let (is_untagging, is_resetting, is_undoing, is_checking_out) =
        (untag.read().is_some(), reset_to.read().is_some(), undoing.read().is_some(), checking_out.read().is_some());
    let reset_sha = reset_to.read().as_ref().map(|commit| commit.sha.clone()).unwrap_or_default();
    let checkout_sha = checking_out.read().as_ref().map(|commit| commit.sha.clone()).unwrap_or_default();
    rsx! {
        if let Some(banner) = banner {
            Banner {
                class: "git-banner",
                container: BannerContainer::Section,
                status: BannerStatus::Info,
                role: "status",
                title: rsx! { {t!("Reorder commits")} },
                description: rsx! { "{banner}" },
                end_content: rsx! {
                    Button { size: Size::Sm, variant: ButtonVariant::Ghost, on_click: move |_| reorder.set(None), {tc!("git", "Cancel")} }
                },
            }
        }
        div {
            class: "git-files-wrap git-listbox",
            tabindex: 0,
            role: "listbox",
            "aria-label": t!("Commits"),
            "aria-multiselectable": "true",
            "data-reordering": "{is_reordering}",
            style: "--git-stack-slots: {slots};",
            onmounted: listbox.mount(),
            onkeydown: on_key_down,
            VirtualList {
                class: "git-commits",
                items: rows(),
                overscan: 12,
                estimate_size: move |_| ROW_HEIGHT,
                scroll_to_index: reveal(),
                scroll_align: ScrollAlign::Auto,
                item_key: move |row: VirtualItem<Row>| match &*row {
                    Row::More => "more".to_owned(),
                    Row::Commit(commit) => commit.sha.clone(),
                },
                render,
            }
        }
        ContextMenu { at: menu_at, items: menu_items, on_close: move |()| menu.set(None) }
        NameDialog {
            open: branch_from.read().is_some(),
            title: t!("Create branch from commit"),
            confirm_label: t!("Create branch"),
            initial: "",
            hint: branch_hint,
            on_close: move |()| branch_from.set(None),
            on_submit: move |name| {
                let from = branch_from.peek().as_ref().map(|commit| commit.sha.clone());
                if from.is_some() {
                    branch_from.set(None);
                    desk.act(GIT_INTENTS.create_branch, GitCreateBranchArgs { name, from, changes: None }, || {});
                }
            },
        }
        NameDialog {
            open: tag_on.read().is_some(),
            title: t!("Create tag"),
            confirm_label: t!("Create tag"),
            initial: "",
            placeholder: t!("Tag name (e.g. v1.2.0)"),
            hint: tag_hint,
            on_close: move |()| tag_on.set(None),
            on_submit: move |name| {
                let sha = tag_on.peek().as_ref().map(|commit| commit.sha.clone());
                if let Some(sha) = sha {
                    tag_on.set(None);
                    desk.act(GIT_INTENTS.create_tag, GitCreateTagArgs { name, sha }, || {});
                }
            },
        }
        ConfirmDialog {
            open: is_untagging,
            title: t!("Delete tag"),
            confirm_label: t!("Delete"),
            danger: true,
            on_close: move |()| untag.set(None),
            message: rsx! { "{untag_text}" },
            on_confirm: move |()| {
                if is_untagging {
                    desk.act(GIT_INTENTS.delete_tag, GitDeleteTagArgs { name: untag_name.clone() }, || {});
                }
            },
        }
        ConfirmDialog {
            open: is_resetting,
            title: t!("Reset to this commit"),
            confirm_label: tc!("git", "Continue"),
            danger: true,
            on_close: move |()| reset_to.set(None),
            message: rsx! { {t!("You have changes in progress. Resetting to an earlier commit can lose some of them. Continue anyway?")} },
            on_confirm: move |()| {
                if is_resetting {
                    reset(reset_sha.clone());
                }
            },
        }
        ConfirmDialog {
            open: is_undoing,
            title: t!("Undo commit"),
            confirm_label: tc!("git", "Continue"),
            danger: true,
            on_close: move |()| undoing.set(None),
            message: rsx! { "{undo_text}" },
            on_confirm: move |()| undo(),
        }
        ConfirmDialog {
            open: is_checking_out,
            title: t!("Checkout commit?"),
            confirm_label: t!("Checkout"),
            danger: true,
            on_close: move |()| checking_out.set(None),
            message: rsx! { {t!("Checking out a commit creates a detached HEAD, and you will no longer be on any branch. Checkout this commit?")} },
            on_confirm: move |()| {
                if is_checking_out {
                    desk.act(GIT_INTENTS.checkout_commit, GitShaArgs { sha: checkout_sha.clone() }, || {});
                }
            },
        }
        CherryPickDialog { shas: cherry(), repository: repository(), on_close: move |()| cherry.set(None), on_pick: on_cherry_pick }
        SquashDialog { target: squashing(), on_close: move |()| squashing.set(None), on_submit: on_squash }
        {rewrite.dialogs}
    }
}

#[component]
fn CommitRow(
    commit: GitCommitItem,
    index: usize,
    picked: bool,
    active: bool,
    is_reordering: bool,
    is_moving: bool,
    insert: Option<&'static str>,
    now: i64,
    on_pick: EventHandler<(String, bool, bool)>,
    on_menu: EventHandler<(GitCommitItem, ContextMenuAt)>,
    on_move: EventHandler<usize>,
) -> Element {
    let reveal = use_container_reveal(true);
    let row = use_element();
    let container = reveal.get_container_props(ContainerRevealOptions { is_active: active, hover_delay: HOVER_INTENT_MS });
    let rest = reveal.get_content_reveal_props(ContentRevealOptions { is_reveal_inverted: true, ..Default::default() });
    let action = reveal.get_content_reveal_props(ContentRevealOptions::default());
    let (sha, pointed, opened) = (commit.sha.clone(), commit.clone(), commit.clone());
    let on_mouse_move = move |event: MouseEvent| {
        let pointer = event.native().map(JsCast::unchecked_into::<web_sys::MouseEvent>);
        if let Some((element, pointer)) = row.element().zip(pointer).filter(|_| is_reordering) {
            let rect = element.rect();
            let is_below = client_point(&pointer).1 > rect.top + rect.height / 2.0;
            on_move.call(index + usize::from(is_below));
        }
    };
    rsx! {
        Item {
            r#as: "div",
            role: "option",
            "aria-selected": "{picked}",
            is_selected: picked,
            density: ItemDensity::Compact,
            class: classes!("git-commit-row", container.class),
            style: container.style,
            reference: row,
            "data-moving": "{is_moving}",
            "data-insert": insert,
            attributes: vec![onmousemove(on_mouse_move)],
            on_click: move |event: MouseEvent| on_pick.call((sha.clone(), event.modifiers().meta(), event.modifiers().shift())),
            on_context_menu: move |event: MouseEvent| {
                event.prevent_default();
                on_menu.call((pointed.clone(), ContextMenuAt::pointer(&event)));
            },
            start_content: rsx! { AvatarStack { people: commit.people.clone() } },
            label: rsx! { "{commit.summary}" },
            label_lines: 1,
            description: rsx! {
                span { class: "git-commit-meta",
                    span { class: "truncate", "{commit.attribution}" }
                    TagBadges { tags: commit.tags.clone() }
                }
            },
            end_content: rsx! {
                span { class: "git-row-end",
                    span { class: classes!("git-row-rest", rest.class), style: rest.style,
                        if commit.unpushed {
                            span { class: "git-unpushed", title: t!("Not pushed to the remote yet"), ArrowUp { size: 12 } }
                        }
                        Timestamp { value: commit.at.clone(), format: TimestampFormat::Relative, r#type: TextLook::Supporting, color: InkColor::Secondary, now, class: "git-commit-time" }
                    }
                    if !is_reordering {
                        span { class: classes!("git-row-action", action.class), style: action.style, onclick: move |event| event.halt(),
                            IconButton {
                                label: t!("Commit menu"),
                                size: Size::Xs,
                                tabindex: -1,
                                class: "git-row-menu",
                                on_click: move |event: MouseEvent| {
                                    if let Some(button) = event.native_target().and_then(|target| target.closest_html("button")) {
                                        on_menu.call((opened.clone(), ContextMenuAt::Button(button.rect())));
                                    }
                                },
                                MoreHorizontal { size: 14 }
                            }
                        }
                    }
                }
            },
        }
    }
}

#[component]
fn TagBadges(tags: Vec<String>) -> Element {
    rsx! {
        for tag in tags {
            Badge { key: "{tag}", variant: BadgeVariant::Neutral, icon: rsx! { Tag { size: 12 } }, label: tag }
        }
    }
}

#[component]
pub fn HistoryDetail(shas: Vec<String>, drawn_at: i64, view: DiffView, on_view: EventHandler<DiffView>, on_open_submodule: EventHandler<String>) -> Element {
    let is_many = shas.len() > 1;
    rsx! {
        if is_many {
            for shas in [shas] {
                CommitsDetail { key: "{shas.join(\",\")}", shas, view, on_view, on_open_submodule }
            }
        } else {
            for sha in shas {
                CommitDetail { key: "{sha}", sha, drawn_at, view, on_view, on_open_submodule }
            }
        }
    }
}

#[component]
fn CommitDetail(sha: String, drawn_at: i64, view: DiffView, on_view: EventHandler<DiffView>, on_open_submodule: EventHandler<String>) -> Element {
    let detail = use_query::<GitCommitDetailValue>(GIT_INTENTS.commit_detail, Some(GitShaArgs { sha }));
    let mut expanded = use_signal(|| false);
    let mut people_open = use_signal(|| false);
    if let Some(error) = detail.error() {
        return rsx! { div { class: "git-pad", InlineError { message: error, on_retry: move |()| detail.refetch() } } };
    }
    let Some(value) = detail.data() else {
        return rsx! { div { class: "git-center", Spinner {} } };
    };
    let long_body = is_long(&value.body);
    let has_body = !value.body.is_empty();
    let is_group = value.people.len() > 1;
    let author_email = value.people.first().map(|person| person.email.clone());
    let source = GitDiffSource::Commit { sha: value.sha.clone() };
    let head = rsx! {
        div { class: "git-inspector-title",
            Heading { level: 3, class: "git-detail-title selectable", RichText { tokens: value.summary_tokens } }
            span { class: "git-detail-sha",
                Code { color: TextColor::Secondary, "{value.short_sha}" }
                CopyButton { text: value.sha }
            }
        }
        if has_body {
            Text {
                r#as: "div",
                color: TextColor::Secondary,
                class: "git-detail-body selectable",
                "data-collapsed": "{long_body && !expanded()}",
                RichText { tokens: value.body_tokens }
            }
        }
        if has_body && long_body {
            Button { size: Size::Sm, variant: ButtonVariant::Link, on_click: move |_| expanded.toggle(),
                if expanded() {
                    {t!("Show less")}
                } else {
                    {t!("Show more")}
                }
            }
        }
        MetadataList { class: "git-detail-meta",
            MetadataListItem { label: rsx! { {if is_group { t!("People") } else { t!("Author") }} },
                if is_group {
                    button {
                        r#type: "button",
                        class: "git-detail-author",
                        "aria-expanded": "{people_open}",
                        onclick: move |_| people_open.toggle(),
                        AvatarStack { people: value.people.clone(), size: AvatarSize::S20 }
                        span { class: "truncate", "{value.attribution}" }
                        ChevronDown { size: 12, class: "git-detail-author-chevron" }
                    }
                } else {
                    span { class: "git-detail-author", title: author_email,
                        AvatarStack { people: value.people.clone(), size: AvatarSize::S20 }
                        span { class: "truncate", "{value.attribution}" }
                    }
                }
            }
            MetadataListItem { label: rsx! { {tc!("git", "Date")} },
                Timestamp { value: value.at, format: TimestampFormat::Relative, r#type: TextLook::Body, color: InkColor::Primary, now: time::now_ms().max(drawn_at) }
            }
            if value.parents.len() > 1 {
                MetadataListItem { label: rsx! { {t!("Merge")} }, {value.parents.join(", ")} }
            }
            MetadataListItem { label: rsx! { {t!("Changes")} }, "{value.change_label}" }
            if !value.tags.is_empty() {
                MetadataListItem { label: rsx! { {t!("Tags")} }, span { class: "git-detail-tags", TagBadges { tags: value.tags } } }
            }
            if let Some(web_url) = value.web_url {
                MetadataListItem { label: rsx! { {t!("Remote")} },
                    Link { href: web_url, target: "_blank", rel: "noreferrer", is_external_link: true, {t!("View on GitHub")} }
                }
            }
        }
        if people_open() && is_group {
            EntryPane { class: "git-detail-people selectable",
                for (key, person) in with_keys(value.people, |person| format!("{}\0{}", person.name, person.email)) {
                    Item {
                        key: "{key}",
                        density: ItemDensity::Compact,
                        label: rsx! { "{person.name}" },
                        description: rsx! { "{person.email}" },
                        label_lines: 1,
                        start_content: rsx! { PersonAvatar { name: person.name.clone(), src: person.avatar.clone(), size: AvatarSize::S20 } },
                        end_content: rsx! { Text { r#type: TextType::Supporting, color: TextColor::Secondary, "{person.role}" } },
                    }
                }
            }
        }
    };
    rsx! { CommitFiles { head, files: value.files, source, view, on_view, on_open_submodule } }
}

#[component]
fn CommitsDetail(shas: Vec<String>, view: DiffView, on_view: EventHandler<DiffView>, on_open_submodule: EventHandler<String>) -> Element {
    let range = use_query::<GitCommitRangeValue>(GIT_INTENTS.commit_range, Some(GitCommitRangeArgs { shas }));
    if let Some(error) = range.error() {
        return rsx! { div { class: "git-pad", InlineError { message: error, on_retry: move |()| range.refetch() } } };
    }
    let Some(value) = range.data() else {
        return rsx! { div { class: "git-center", Spinner {} } };
    };
    if !value.contiguous {
        return rsx! {
            Empty {
                title: t!("You can't view a diff when the selected commits aren't consecutive."),
                hint: t!("Choose one commit or consecutive commits to see a diff. Right-click the selected commits to cherry-pick, squash or reorder them."),
            }
        };
    }
    let source = GitDiffSource::Range { from: value.from, to: value.to };
    let head = rsx! {
        Heading { level: 3, class: "git-detail-title", "{value.title}" }
        div { class: "git-detail-range selectable",
            for commit in value.commits {
                div { key: "{commit.sha}", class: "git-detail-range-row",
                    Code { color: TextColor::Secondary, "{commit.short_sha}" }
                    span { class: "truncate", "{commit.summary}" }
                }
            }
        }
        MetadataList { class: "git-detail-meta", MetadataListItem { label: rsx! { {t!("Changes")} }, "{value.change_label}" } }
    };
    rsx! { CommitFiles { head, files: value.files, source, view, on_view, on_open_submodule } }
}

#[component]
fn CommitFiles(
    head: Element,
    files: Vec<GitCommitFile>,
    source: GitDiffSource,
    view: DiffView,
    on_view: EventHandler<DiffView>,
    on_open_submodule: EventHandler<String>,
) -> Element {
    let mut path = use_signal(|| None::<String>);
    let found = path.read().as_ref().and_then(|path| files.iter().position(|file| file.path == *path));
    let at = found.or((!files.is_empty()).then_some(0));
    let selected = at.map(|at| files[at].clone());
    let paths: Vec<String> = files.iter().map(|file| file.path.clone()).collect();
    let keys = use_list_keys(files.len(), at, move |index| path.set(Some(paths[index].clone())));
    let args = selected.as_ref().map(|file| GitDiffArgs {
        source,
        path: file.path.clone(),
        old_path: file.old_path.clone(),
        hide_whitespace: view.hide_whitespace.then_some(true),
        force: None,
    });
    let diff = use_git_diff(args, ());
    let count = files.len();
    rsx! {
        Workbench {
            label: t!("Commit details"),
            editor: rsx! {
                if selected.is_none() {
                    Empty { title: t!("No changed files.") }
                }
                for file in selected {
                    DiffPane {
                        key: "{file.path}",
                        path: file.path.clone(),
                        query: diff.query,
                        on_show_large: diff.show_large,
                        view,
                        on_view,
                        on_open_submodule,
                        title: rsx! {
                            StatusMark { status: file.status, label: file.status_label.clone() }
                            FileName { path: file.path.clone(), old_path: file.old_path.clone() }
                        },
                    }
                }
            },
            inspector: rsx! {
                div { class: "git-inspector-head", {head} }
                div { class: "git-inspector-files",
                    div { class: "git-inspector-caption",
                        Text { r#type: TextType::Label, {t!("Changed files")} }
                        Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, "{count}" }
                    }
                    div {
                        class: "git-inspector-list git-listbox",
                        role: "listbox",
                        "aria-label": t!("Changed files"),
                        tabindex: 0,
                        onmounted: keys.reference.mount(),
                        onkeydown: keys.on_key_down,
                        for (index , file) in files.into_iter().enumerate() {
                            CommitFileRow { key: "{file.path}", picked: at == Some(index), file, on_pick: move |next| path.set(Some(next)) }
                        }
                    }
                }
            },
        }
    }
}

#[component]
fn CommitFileRow(file: GitCommitFile, picked: bool, on_pick: EventHandler<String>) -> Element {
    let title = file.old_path.as_ref().map_or_else(|| file.path.clone(), |old_path| format!("{old_path} → {}", file.path));
    let path = file.path.clone();
    rsx! {
        Item {
            r#as: "div",
            role: "option",
            "aria-selected": "{picked}",
            is_selected: picked,
            density: ItemDensity::Compact,
            class: "git-file",
            title,
            on_click: move |_| on_pick.call(path.clone()),
            label: rsx! { FileName { path: file.path.clone() } },
            label_lines: 1,
            end_content: rsx! {
                span { class: "git-file-end",
                    Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, class: "git-file-note", "{file.change_label}" }
                    StatusMark { status: file.status, label: file.status_label.clone() }
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::parts::list_step;
    use crate::samples::{commit, repository};

    fn commits(shas: &[&str]) -> Vec<GitCommitItem> {
        shas.iter().map(|sha| commit(sha)).collect()
    }

    fn picked(shas: &[&str]) -> Vec<String> {
        shas.iter().map(|sha| sha.to_string()).collect()
    }

    #[test]
    fn 원본의_커밋_고르기와_순서_바꾸기를_그대로_따른다() {
        let cases: Vec<Value> = serde_json::from_str(include_str!("../tests/golden/history.json")).unwrap();
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        for case in &cases {
            let commits: Vec<GitCommitItem> =
                case["commits"].as_array().unwrap().iter().map(|row| GitCommitItem { local: row[1] == true, ..commit(row[0].as_str().unwrap()) }).collect();
            let mut repository = repository();
            repository.remote.kind = serde_json::from_value(case["kind"].clone()).unwrap();
            let mut selected: Vec<String> = serde_json::from_value(case["start"].clone()).unwrap();
            let mut anchor = None::<String>;
            let mut moving = None::<Reorder>;
            if selected.is_empty() {
                selected = vec![commits[0].sha.clone()];
                assert_eq!(json!([["select", selected]]), case["first"]);
            }
            for entry in case["steps"].as_array().unwrap() {
                let step = entry["step"].as_array().unwrap();
                let mut events = Vec::new();
                match step[0].as_str().unwrap() {
                    "click" => {
                        let sha = text(&step[1]);
                        let pick = pick(&commits, &selected, anchor.as_deref(), &sha, step[2] == true, step[3] == true);
                        if pick.anchors {
                            anchor = Some(sha);
                        }
                        if let Some(next) = pick.selected {
                            events.push(json!(["select", next]));
                            selected = next;
                        }
                        events.extend(pick.opens.then(|| json!(["open"])));
                    }
                    "reorder" => {
                        let sha = text(&step[1]);
                        if !selected.contains(&sha) {
                            anchor = Some(sha.clone());
                            events.push(json!(["select", [sha]]));
                            selected = vec![sha.clone()];
                        }
                        let shas = if selected.len() > 1 { in_list(&commits, &selected) } else { vec![sha] };
                        let at = index_of(&commits, &shas[0]).unwrap();
                        moving = Some(Reorder { shas, at });
                    }
                    "over" => {
                        let at = step[1].as_u64().unwrap() as usize + usize::from(step[2] == true);
                        moving = moving.map(|moving| Reorder { at, ..moving });
                    }
                    _ => match (text(&step[1]).as_str(), moving.take()) {
                        ("Escape", Some(_)) => {}
                        ("Enter", Some(moving)) => {
                            if let Some(Landing { before, is_forced }) = landing(&repository, &commits, &moving) {
                                events.push(json!(["begin", is_forced]));
                                events.push(json!([GIT_INTENTS.reorder, GitReorderArgs { shas: moving.shas, before, changes: None }]));
                            }
                        }
                        (key, Some(reorder)) => {
                            moving = Some(Reorder { at: stepped(reorder.at, key == "ArrowUp", commits.len()), ..reorder });
                        }
                        ("Enter", None) => events.extend((!selected.is_empty()).then(|| json!(["open"]))),
                        (key, None) => {
                            let focused = focused_sha(&selected, anchor.as_deref()).and_then(|sha| index_of(&commits, &sha));
                            if let Some(next) = list_step(key, false, focused, commits.len(), 10) {
                                selected = vec![commits[next].sha.clone()];
                                anchor = selected.first().cloned();
                                events.push(json!(["select", selected]));
                            }
                        }
                    },
                }
                assert_eq!(json!(events), entry["events"], "{entry}");
                let marks: Vec<Value> =
                    (0..commits.len()).filter_map(|index| Some(json!([index, insert_mark(moving.as_ref(), index, commits.len())?]))).collect();
                assert_eq!(json!(marks), entry["marks"], "{entry}");
                assert_eq!(json!(moving.as_ref().map_or(Vec::new(), |moving| moving.shas.clone())), entry["moving"], "{entry}");
            }
        }
    }

    #[test]
    fn 고른_커밋은_목록_차례로_늘어선다() {
        let commits = commits(&["d", "c", "b", "a"]);
        assert_eq!(in_list(&commits, &picked(&["a", "없음", "c"])), ["c", "a"]);
        assert_eq!(pick_range(&commits, "a", "c"), Some(picked(&["c", "b", "a"])));
        assert_eq!(pick_range(&commits, "없음", "c"), None);
    }

    #[test]
    fn 커맨드로_하나를_빼도_아무것도_남지_않게는_하지_않는다() {
        let commits = commits(&["c", "b", "a"]);
        assert_eq!(pick_toggle(&commits, &picked(&["a"]), "c"), Some(picked(&["c", "a"])));
        assert_eq!(pick_toggle(&commits, &picked(&["c", "a"]), "c"), Some(picked(&["a"])));
        assert_eq!(pick_toggle(&commits, &picked(&["a"]), "a"), None);
    }

    #[test]
    fn 제자리로_옮기면_차례를_바꾸지_않는다() {
        let commits = commits(&["d", "c", "b", "a"]);
        let moving = |shas: &[&str], at| Reorder { shas: picked(shas), at };
        assert!(is_same_order(&commits, &moving(&["c", "b"], 1)));
        assert!(is_same_order(&commits, &moving(&["c", "b"], 3)));
        assert!(!is_same_order(&commits, &moving(&["c", "b"], 0)));
        assert!(!is_same_order(&commits, &moving(&["c", "b"], 4)));
        assert!(!is_same_order(&commits, &moving(&["d", "b"], 1)));
        assert!(!is_same_order(&commits, &moving(&["c", "없음"], 1)));
    }

    #[test]
    fn 넣을_자리는_그_줄_앞이거나_마지막_줄_뒤다() {
        let moving = |at| Reorder { shas: picked(&["a"]), at };
        assert_eq!(insert_mark(Some(&moving(1)), 1, 3), Some("before"));
        assert_eq!(insert_mark(Some(&moving(3)), 2, 3), Some("after"));
        assert_eq!(insert_mark(Some(&moving(3)), 1, 3), None);
        assert_eq!(insert_mark(None, 1, 3), None);
    }

    #[test]
    fn 올린_커밋을_고쳐_쓰면_강제_푸시가_필요하다() {
        let mut commits = commits(&["b", "a"]);
        commits[0].local = true;
        commits[1].local = false;
        let mut repository = repository();
        repository.remote.kind = GitRemoteActionKind::Fetch;
        assert!(rewrites_pushed(&repository, &commits, &picked(&["b", "a"])));
        assert!(!rewrites_pushed(&repository, &commits, &picked(&["b"])));
        repository.remote.kind = GitRemoteActionKind::Publish;
        assert!(!rewrites_pushed(&repository, &commits, &picked(&["a"])));
    }

    #[test]
    fn 긴_본문은_여섯_줄이나_사백팔십_자를_넘는다() {
        assert!(!is_long("1\n2\n3\n4\n5\n6"));
        assert!(is_long("1\n2\n3\n4\n5\n6\n7"));
        assert!(!is_long(&"가".repeat(480)));
        assert!(is_long(&"가".repeat(481)));
    }

    #[test]
    fn 얼굴_자리는_하나부터_셋까지다() {
        assert_eq!(avatar_slots(&[]), 1);
        let mut many = commit("a");
        many.people = vec![many.people[0].clone(); 5];
        assert_eq!(avatar_slots(&[commit("b"), many]), 3);
        assert_eq!(avatar_slots(&[commit("b")]), 1);
    }

    #[test]
    fn 열쇠는_닻이_고른_것_안에_있을_때만_닻에서_시작한다() {
        let selected = picked(&["c", "a"]);
        assert_eq!(focused_sha(&selected, Some("a")).as_deref(), Some("a"));
        assert_eq!(focused_sha(&selected, Some("b")).as_deref(), Some("c"));
        assert_eq!(focused_sha(&[], Some("b")), None);
    }

    #[test]
    fn 합칠_때_함께_쓴_사람의_사진은_보내지_않는다() {
        let person = GitIdentity { name: "a".to_owned(), email: "a@x".to_owned(), avatar: Some("x.png".to_owned()) };
        let target = SquashTarget { shas: picked(&["b"]), onto: "a".to_owned() };
        let message = GitCommitMessage { summary: "s".to_owned(), description: "d".to_owned(), co_authors: Some(vec![person]) };
        let args = squash_args(target.clone(), message.clone());
        assert_eq!(args.co_authors.unwrap()[0].avatar, None);
        assert_eq!(squash_args(target, GitCommitMessage { co_authors: Some(Vec::new()), ..message }).co_authors, None);
    }
}
