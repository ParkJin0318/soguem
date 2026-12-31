use std::collections::HashSet;
use std::rc::Rc;

use shared_protocol::{
    GIT_INTENTS, GitAddRepositoryArgs, GitBusyAction, GitChangedFile, GitCommitArgs, GitCommitMessage, GitConflictSide, GitDiffArgs, GitDiffSource,
    GitDiscardArgs, GitDiscardLinesArgs, GitFileStatus, GitIdentity, GitIgnoreArgs, GitIncludeArgs, GitIncludeLinesArgs, GitInclusion, GitRemoteAction,
    GitRemoteActionKind, GitRepositoryValue, GitResolveConflictArgs, NoArgs,
};
use ui_base::icons::{Archive, ArrowDown, ArrowUp, Files, FolderOpen, History, MoreHorizontal, PencilLine, RefreshCw, Undo2, UploadCloud, UserMinus, UserPlus};
use ui_base::prelude::*;
use ui_kit::ui::{
    AvatarSize, Banner, BannerStatus, ContainerRevealOptions, ContentRevealOptions, ControlSize, EmptyState, FieldStatus, FieldStatusType, Heading, Item,
    ItemDensity, List, ListItem, Text, TextArea, TextColor, TextInput, TextJustify, TextType, use_container_reveal,
};
use ui_kit::{
    Button, ButtonVariant, ConfirmDialog, ContextMenu, ContextMenuAt, Empty, IconButton, Menu, MenuAlign, MenuItem, MenuTrigger, ScrollAlign, Size,
    VirtualItem, VirtualList, write_clipboard,
};

use crate::co_authors::CoAuthorField;
use crate::desk::{Report, open_in_app, reveal, use_desk};
use crate::diff::{DiffPane, DiffView, DiscardLines, IncludeLines, use_git_diff};
use crate::dropdown::HOVER_INTENT_MS;
use crate::parts::{FileName, IncludeBox, PersonAvatar, StatusMark, absolute, is_menu_key, pressed_step, use_list_keys};
use crate::workbench::Workbench;

#[derive(Clone, Debug, PartialEq)]
pub enum ChangesSelection {
    File(String),
    Files(Vec<String>),
    Stash,
}

impl ChangesSelection {
    fn of(mut paths: Vec<String>) -> Self {
        match paths.len() {
            1 => ChangesSelection::File(paths.remove(0)),
            _ => ChangesSelection::Files(paths),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommitDraft {
    pub summary: String,
    pub description: String,
    pub co_authors: Option<Vec<GitIdentity>>,
    pub amend: bool,
}

impl CommitDraft {
    pub fn of(message: GitCommitMessage, amend: bool) -> Self {
        CommitDraft { summary: message.summary, description: message.description, co_authors: message.co_authors, amend }
    }

    fn is_blank(&self) -> bool {
        jskit::text::trim(&self.summary).is_empty()
    }

    fn args(&self) -> GitCommitArgs {
        let people = self
            .co_authors
            .iter()
            .flatten()
            .map(|person| GitIdentity { name: person.name.clone(), email: person.email.clone(), avatar: None })
            .collect::<Vec<_>>();
        GitCommitArgs {
            summary: self.summary.clone(),
            description: self.description.clone(),
            amend: self.amend.then_some(true),
            co_authors: (!people.is_empty()).then_some(people),
        }
    }
}

const IDEAL_SUMMARY: usize = 50;
const ROW_HEIGHT: f64 = 28.0;

fn selected_paths(selection: Option<&ChangesSelection>) -> &[String] {
    match selection {
        Some(ChangesSelection::File(path)) => std::slice::from_ref(path),
        Some(ChangesSelection::Files(paths)) => paths,
        Some(ChangesSelection::Stash) | None => &[],
    }
}

fn position(files: &[GitChangedFile], path: &str) -> Option<usize> {
    files.iter().position(|file| file.path == path)
}

fn listed(files: &[GitChangedFile], keep: impl Fn(&str) -> bool) -> Vec<String> {
    files.iter().map(|file| &file.path).filter(|path| keep(path)).cloned().collect()
}

fn pick_range(files: &[GitChangedFile], anchor: &str, path: &str) -> Option<ChangesSelection> {
    let (from, to) = position(files, anchor).zip(position(files, path))?;
    let paths = files[from.min(to)..=from.max(to)].iter().map(|file| file.path.clone()).collect();
    Some(ChangesSelection::of(paths))
}

fn pick_toggle(files: &[GitChangedFile], picked: &[String], path: &str) -> ChangesSelection {
    let mut next: HashSet<&str> = picked.iter().map(String::as_str).collect();
    if next.contains(path) && next.len() > 1 {
        next.remove(path);
    } else {
        next.insert(path);
    }
    ChangesSelection::of(listed(files, |path| next.contains(path)))
}

#[derive(Clone, Debug, PartialEq)]
struct Pick {
    selection: ChangesSelection,
    anchors: bool,
    opens: bool,
}

fn pick(files: &[GitChangedFile], picked: &[String], anchor: Option<&str>, path: &str, meta: bool, shift: bool) -> Pick {
    if let Some(selection) = anchor.filter(|_| shift).and_then(|anchor| pick_range(files, anchor, path)) {
        return Pick { selection, anchors: false, opens: false };
    }
    if meta {
        return Pick { selection: pick_toggle(files, picked, path), anchors: true, opens: false };
    }
    Pick { selection: ChangesSelection::File(path.to_owned()), anchors: true, opens: true }
}

fn include_picked(files: &[GitChangedFile], picked: &[String]) -> (Vec<String>, bool) {
    let rows: Vec<&GitChangedFile> = files.iter().filter(|file| picked.contains(&file.path)).collect();
    let all = rows.iter().all(|file| file.included == GitInclusion::All);
    (rows.iter().map(|file| file.path.clone()).collect(), !all)
}

fn menu_paths(files: &[GitChangedFile], picked: &HashSet<String>, path: &str) -> Vec<String> {
    if picked.contains(path) && picked.len() > 1 { listed(files, |path| picked.contains(path)) } else { vec![path.to_owned()] }
}

fn focused_at(files: &[GitChangedFile], picked: &[String], anchor: Option<&str>) -> Option<usize> {
    let path = anchor.filter(|anchor| picked.iter().any(|path| path == anchor)).or_else(|| picked.first().map(String::as_str))?;
    position(files, path)
}

pub(crate) fn kept_selection(repository: &GitRepositoryValue, picked: Option<&ChangesSelection>) -> Option<ChangesSelection> {
    let files = &repository.files;
    let first = || files.first().map(|file| ChangesSelection::File(file.path.clone()));
    let kept = match picked {
        None => None,
        Some(ChangesSelection::Stash) => repository.stash.is_some().then_some(ChangesSelection::Stash),
        Some(ChangesSelection::File(path)) => position(files, path).map(|_| ChangesSelection::File(path.clone())),
        Some(ChangesSelection::Files(paths)) => {
            let known: HashSet<&str> = files.iter().map(|file| file.path.as_str()).collect();
            let remaining: Vec<String> = paths.iter().filter(|path| known.contains(path.as_str())).cloned().collect();
            (!remaining.is_empty()).then(|| ChangesSelection::of(remaining))
        }
    };
    kept.or_else(first)
}

fn can_submit(repository: &GitRepositoryValue, draft: &CommitDraft) -> bool {
    !draft.is_blank() && repository.busy.is_none() && if draft.amend { repository.conflict.is_none() } else { repository.can_commit }
}

#[derive(Clone, PartialEq)]
struct FileMenu {
    at: ContextMenuAt,
    paths: Vec<String>,
    file: GitChangedFile,
}

#[component]
pub fn ChangesSidebar(
    repository: ReadSignal<GitRepositoryValue>,
    selection: ReadSignal<Option<ChangesSelection>>,
    on_select: EventHandler<ChangesSelection>,
    on_open: EventHandler<()>,
    draft: ReadSignal<CommitDraft>,
    on_draft: EventHandler<(String, CommitDraft)>,
    report: Report,
    on_show_history: EventHandler<()>,
) -> Element {
    let desk = use_desk(report);
    let mut menu = use_signal(|| None::<FileMenu>);
    let mut discarding = use_signal(|| None::<Vec<String>>);
    let mut anchor = use_hook(|| CopyValue::new(None::<String>));
    let mut scrolled = use_signal(|| None::<i64>);
    let list = use_element();
    let files = use_memo(move || Rc::new(repository.read().files.clone()));
    let picked = use_memo(move || selected_paths(selection.read().as_ref()).iter().cloned().collect::<HashSet<String>>());
    let locked = use_memo(move || {
        let repository = repository.read();
        repository.busy.is_some() || repository.conflict.is_some()
    });
    let shell = shell::bridge();

    let mut scroll_to = move |index: Option<i64>| {
        if *scrolled.peek() != index {
            scrolled.set(index);
        }
    };
    let include = use_callback(move |(paths, include): (Option<Vec<String>>, bool)| desk.run(GIT_INTENTS.include, GitIncludeArgs { paths, include }));
    let commit = use_callback(move |()| {
        let draft = draft.peek().clone();
        if draft.is_blank() {
            return;
        }
        let id = repository.peek().id.clone();
        desk.then(GIT_INTENTS.commit, draft.args(), move |_: Value| on_draft.call((id, CommitDraft::default())));
    });
    let undo = move |_| {
        let id = repository.peek().id.clone();
        desk.then(GIT_INTENTS.undo_commit, NoArgs, move |message: GitCommitMessage| on_draft.call((id, CommitDraft::of(message, false))));
    };

    let on_pick = use_callback(move |(path, meta, shift): (String, bool, bool)| {
        scroll_to(None);
        let next = {
            let picked = selected_paths(selection.peek().as_ref()).to_vec();
            pick(&repository.peek().files, &picked, anchor.peek().as_deref(), &path, meta, shift)
        };
        if next.anchors {
            anchor.set(Some(path));
        }
        on_select.call(next.selection);
        if next.opens {
            on_open.call(());
        }
    });
    let open_menu = use_callback(move |(file, at): (GitChangedFile, ContextMenuAt)| {
        let (paths, was_picked) = {
            let picked = picked.peek();
            (menu_paths(&repository.peek().files, &picked, &file.path), picked.contains(&file.path))
        };
        if paths.len() == 1 && !was_picked {
            on_select.call(ChangesSelection::File(file.path.clone()));
        }
        menu.set(Some(FileMenu { at, paths, file }));
    });
    let on_key_down = move |event: KeyboardEvent| {
        let files = repository.peek().files.clone();
        let chosen = selected_paths(selection.peek().as_ref()).to_vec();
        let focused = focused_at(&files, &chosen, anchor.peek().as_deref());
        let key = event.key().to_string();
        if is_menu_key(&key, event.modifiers().shift()) {
            let Some((file, list)) = focused.map(|at| &files[at]).zip(list.element()) else { return };
            let row = list.query_all_html("[data-path]").into_iter().find(|row| row.get_attribute("data-path").as_ref() == Some(&file.path));
            if let Some(row) = row {
                event.prevent_default();
                open_menu.call((file.clone(), ContextMenuAt::Button(row.rect())));
            }
            return;
        }
        if let Some(next) = pressed_step(&event, focused, files.len()) {
            event.prevent_default();
            let path = files[next].path.clone();
            anchor.set(Some(path.clone()));
            scroll_to(Some(next as i64));
            on_select.call(ChangesSelection::File(path));
            return;
        }
        if chosen.is_empty() {
            return;
        }
        if key == "Enter" && event.native_target() == list.element() {
            event.prevent_default();
            on_open.call(());
            return;
        }
        if key == " " && !*locked.peek() {
            event.prevent_default();
            let (paths, value) = include_picked(&files, &chosen);
            include.call((Some(paths), value));
        }
    };

    let now = repository.read();
    let busy = now.busy.is_some();
    let is_locked = locked();
    let head_items = vec![
        MenuItem::new(t!("Stash all changes"), move || desk.run(GIT_INTENTS.stash, NoArgs)).disabled(is_locked || now.branch.is_none() || now.stash.is_some()),
        MenuItem::new(t!("Discard all changes…"), move || {
            let paths = repository.peek().files.iter().map(|file| file.path.clone()).collect();
            discarding.set(Some(paths));
        })
        .danger(true)
        .divider(true)
        .disabled(busy),
    ];

    let file_items = move |file: GitChangedFile, paths: Vec<String>| -> Vec<MenuItem> {
        let ignore = move |path: &str| desk.run(GIT_INTENTS.ignore, GitIgnoreArgs { path: path.to_owned() });
        if paths.len() > 1 {
            let count = paths.len() as i64;
            let untracked = now.files.iter().filter(|file| paths.contains(&file.path)).all(|file| file.status == GitFileStatus::Untracked);
            let (added, removed, discarded, ignored, copied) = (paths.clone(), paths.clone(), paths.clone(), paths.clone(), paths.join("\n"));
            let mut items = vec![
                MenuItem::new(t!("Include {pathsCount, plural, one {# file} other {# files}} in commit", pathsCount = count), move || {
                    include.call((Some(added.clone()), true));
                })
                .disabled(is_locked),
                MenuItem::new(t!("Exclude {pathsCount, plural, one {# file} other {# files}} from commit", pathsCount = count), move || {
                    include.call((Some(removed.clone()), false));
                })
                .disabled(is_locked),
                MenuItem::new(t!("Discard changes to {pathsCount, plural, one {# file} other {# files}}…", pathsCount = count), move || {
                    discarding.set(Some(discarded.clone()));
                })
                .danger(true)
                .divider(true)
                .disabled(busy),
            ];
            if untracked {
                items.push(MenuItem::new(t!("Add to .gitignore"), move || ignored.iter().for_each(|path| ignore(path))));
            }
            items.push(MenuItem::new(t!("Copy path"), move || write_clipboard(&copied)).divider(true));
            return items;
        }
        let path = file.path;
        let full = absolute(&now.id, &path);
        let resolve = move |path: String, side: GitConflictSide| desk.run(GIT_INTENTS.resolve_conflict, GitResolveConflictArgs { path, side });
        let mut items = Vec::new();
        let conflicted = file.conflict.is_some();
        if let Some(conflict) = file.conflict {
            let (ours, theirs) = (path.clone(), path.clone());
            items.push(MenuItem::new(conflict.ours_label, move || resolve(ours.clone(), GitConflictSide::Ours)));
            items.push(MenuItem::new(conflict.theirs_label, move || resolve(theirs.clone(), GitConflictSide::Theirs)));
        }
        let (discarded, ignored, copied, copied_full) = (path.clone(), path.clone(), path, full.clone());
        items
            .push(MenuItem::new(t!("Discard changes…"), move || discarding.set(Some(vec![discarded.clone()]))).danger(true).divider(conflicted).disabled(busy));
        if file.status == GitFileStatus::Untracked {
            items.push(MenuItem::new(t!("Add to .gitignore"), move || ignore(&ignored)));
        }
        items.push(MenuItem::new(t!("Copy path"), move || write_clipboard(&copied)).divider(true));
        items.push(MenuItem::new(t!("Copy full path"), move || write_clipboard(&copied_full)));
        if let Some(shell) = shell.clone().filter(|_| file.status != GitFileStatus::Deleted) {
            let (opener, target) = (shell.clone(), full.clone());
            items.push(MenuItem::new(t!("Show in Finder"), move || reveal(&shell, &full)).divider(true));
            items.push(MenuItem::new(t!("Open in default app"), move || open_in_app(&opener, target.clone())));
        }
        items
    };
    let (at, menu_items) = match menu() {
        None => (None, Vec::new()),
        Some(FileMenu { at, paths, file }) => (Some(at), file_items(file, paths)),
    };
    let render = move |file: VirtualItem<GitChangedFile>| {
        let active = menu.read().as_ref().is_some_and(|menu| menu.file.path == file.path);
        rsx! {
            FileRow {
                picked: picked.read().contains(&file.path),
                locked: locked(),
                active,
                file: file.value(),
                on_pick,
                on_menu: open_menu,
                on_include: include,
            }
        }
    };

    let repository_now = repository.read();
    let empty = repository_now.files.is_empty();
    let undoable = repository_now.last_commit.as_ref().filter(|commit| commit.recent && commit.undoable).map(|commit| commit.summary.clone());
    let author = repository_now.author.clone();
    rsx! {
        div { class: "git-changes-head",
            IncludeBox {
                state: repository_now.include_all,
                disabled: is_locked || empty,
                label: t!("Include all"),
                on_change: move |value| include.call((None, value)),
            }
            Text { r#type: TextType::Supporting, color: TextColor::Secondary, max_lines: 1, class: "git-grow", "{repository_now.changes_label}" }
            Menu {
                align: MenuAlign::Right,
                items: head_items,
                trigger: move |MenuTrigger { open, .. }| rsx! {
                    IconButton { label: t!("Changes menu"), size: Size::Xs, disabled: empty, on_click: move |_| open.call(()), MoreHorizontal { size: 14 } }
                },
            }
        }
        if empty {
            NoChanges { repository: repository_now.clone(), report, on_show_history }
        }
        div {
            class: "git-files-wrap git-listbox",
            hidden: empty,
            tabindex: 0,
            role: "listbox",
            "aria-multiselectable": "true",
            "aria-label": tc!("git", "Changed files"),
            onmounted: list.mount(),
            onkeydown: on_key_down,
            VirtualList {
                class: "git-files",
                items: files(),
                item_key: move |file: VirtualItem<GitChangedFile>| file.path.clone(),
                estimate_size: move |_| ROW_HEIGHT,
                overscan: 12,
                scroll_to_index: scrolled(),
                scroll_align: ScrollAlign::Auto,
                render,
            }
        }
        if let Some(stash) = repository_now.stash.as_ref() {
            div { class: "git-stash-row",
                Item {
                    density: ItemDensity::Compact,
                    is_selected: matches!(*selection.read(), Some(ChangesSelection::Stash)),
                    on_click: move |_| {
                        on_select.call(ChangesSelection::Stash);
                        on_open.call(());
                    },
                    start_content: rsx! { Archive { size: 16 } },
                    label: rsx! { "{stash.label}" },
                    end_content: rsx! { Text { r#type: TextType::Supporting, color: TextColor::Secondary, {t!("View")} } },
                }
            }
        }
        if repository_now.conflict.is_none() {
            CommitComposer {
                repository: repository_now.clone(),
                draft: draft(),
                on_draft: move |draft| {
                    let id = repository.peek().id.clone();
                    on_draft.call((id, draft));
                },
                can_submit: can_submit(&repository_now, &draft.read()),
                on_commit: commit,
            }
        }
        if let Some(summary) = undoable {
            div { class: "git-recent",
                Item {
                    density: ItemDensity::Compact,
                    title: "{summary}",
                    label: rsx! { "{summary}" },
                    description: rsx! { {t!("Committed just now")} },
                    label_lines: 1,
                    start_content: author.map(|author| rsx! { PersonAvatar { name: author.name, src: author.avatar, size: AvatarSize::S24 } }),
                    end_content: rsx! {
                        Button { size: Size::Sm, disabled: busy, on_click: undo, Undo2 { size: 14 } {t!("Undo")} }
                    },
                }
            }
        }
        ContextMenu { at, items: menu_items, on_close: move |()| menu.set(None) }
        DiscardDialog {
            paths: discarding(),
            on_close: move |()| discarding.set(None),
            on_confirm: move |paths| desk.run(GIT_INTENTS.discard, GitDiscardArgs { paths }),
        }
    }
}

#[component]
fn FileRow(
    file: GitChangedFile,
    picked: bool,
    locked: bool,
    active: bool,
    on_pick: EventHandler<(String, bool, bool)>,
    on_menu: EventHandler<(GitChangedFile, ContextMenuAt)>,
    on_include: EventHandler<(Option<Vec<String>>, bool)>,
) -> Element {
    let reveal = use_container_reveal(true);
    let container = reveal.get_container_props(ContainerRevealOptions { is_active: active, hover_delay: HOVER_INTENT_MS });
    let rest = reveal.get_content_reveal_props(ContentRevealOptions { is_reveal_inverted: true, ..Default::default() });
    let action = reveal.get_content_reveal_props(ContentRevealOptions::default());
    let title = file.old_path.as_ref().map_or_else(|| file.path.clone(), |old_path| format!("{old_path} → {}", file.path));
    let (path, included_path) = (file.path.clone(), file.path.clone());
    let (pointed, opened) = (file.clone(), file.clone());
    rsx! {
        Item {
            r#as: "div",
            role: "option",
            "aria-selected": "{picked}",
            is_selected: picked,
            density: ItemDensity::Compact,
            "data-path": "{file.path}",
            class: classes!("git-file", container.class),
            style: container.style,
            title,
            on_mouse_down: move |event: MouseEvent| {
                if event.modifiers().shift() {
                    event.prevent_default();
                }
            },
            on_click: move |event: MouseEvent| on_pick.call((path.clone(), event.modifiers().meta(), event.modifiers().shift())),
            on_context_menu: move |event: MouseEvent| {
                event.prevent_default();
                on_menu.call((pointed.clone(), ContextMenuAt::pointer(&event)));
            },
            start_content: rsx! {
                IncludeBox {
                    state: file.included,
                    disabled: locked,
                    label: t!("Include {path}", path = file.path.clone()),
                    on_change: move |value| on_include.call((Some(vec![included_path.clone()]), value)),
                }
            },
            label: rsx! { FileName { path: file.path.clone(), old_path: file.old_path.clone() } },
            label_lines: 1,
            end_content: rsx! {
                span { class: "git-file-end",
                    if let Some(conflict) = file.conflict.as_ref() {
                        Text {
                            r#type: TextType::Supporting,
                            color: TextColor::Secondary,
                            max_lines: 1,
                            class: "git-file-note",
                            "data-resolved": "{conflict.resolved}",
                            "{conflict.label}"
                        }
                    }
                    span { class: "git-row-end",
                        span { class: classes!("git-row-rest", rest.class), style: rest.style, StatusMark { status: file.status, label: file.status_label.clone() } }
                        span { class: classes!("git-row-action", action.class), style: action.style, onclick: move |event| event.halt(),
                            IconButton {
                                label: t!("File menu"),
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

#[derive(Clone, Copy, PartialEq)]
enum ComposerField {
    Summary,
    Description,
}

#[component]
fn CommitComposer(
    repository: GitRepositoryValue,
    draft: ReadSignal<CommitDraft>,
    on_draft: EventHandler<CommitDraft>,
    can_submit: bool,
    on_commit: EventHandler<()>,
) -> Element {
    let body = use_element();
    let mut co_open = use_signal(|| false);
    let now = draft();
    let co_authors = now.co_authors.clone().unwrap_or_default();
    let show_co_authors = co_open() || !co_authors.is_empty();
    let toggle_co_authors = move |_| {
        if show_co_authors {
            on_draft.call(CommitDraft { co_authors: None, ..draft.peek().clone() });
            co_open.set(false);
        } else {
            co_open.set(true);
        }
    };
    let length = jskit::text::len(&now.summary);
    let status = (length > IDEAL_SUMMARY).then(|| FieldStatus {
        r#type: FieldStatusType::Warning,
        message: Some(t!(
            "{summaryCount} characters. A good summary is {IDEAL_SUMMARY} characters or fewer. Put anything more in the description.",
            summaryCount = length as i64,
            IDEAL_SUMMARY = IDEAL_SUMMARY as i64
        )),
    });
    let committing = repository.busy_action == Some(GitBusyAction::Commit);
    let on_key_down = move |event: KeyboardEvent, field: ComposerField| {
        if event.key() != Key::Enter || event.is_composing() {
            return;
        }
        if event.modifiers().meta() {
            event.prevent_default();
            on_commit.call(());
        } else if field == ComposerField::Summary && !event.modifiers().shift() {
            event.prevent_default();
            body.focus();
        }
    };
    let toggle_label = if show_co_authors { t!("Remove co-authors") } else { t!("Add co-authors") };
    let author = repository.author.as_ref().map(|author| {
        let title = format!("{} <{}>", author.name, author.email);
        rsx! { PersonAvatar { name: author.name.clone(), src: author.avatar.clone(), size: AvatarSize::S24, title } }
    });
    let submit_label = match (&repository.busy, committing, now.amend) {
        (busy, true, _) => busy.clone().unwrap_or_default(),
        (_, false, true) => t!("Amend last commit"),
        (_, false, false) => repository.commit_label.clone(),
    };
    let hint = repository.commit_hint.clone().filter(|_| !now.amend);
    rsx! {
        div { class: "git-commit",
            if now.amend {
                Banner {
                    status: BannerStatus::Info,
                    icon: rsx! { PencilLine { size: 16 } },
                    title: rsx! { {t!("Amending the last commit")} },
                    end_content: rsx! {
                        Button { size: Size::Sm, variant: ButtonVariant::Ghost, on_click: move |_| on_draft.call(CommitDraft::default()), {t!("Stop amending")} }
                    },
                }
            }
            div { class: "git-commit-summary",
                {author}
                TextInput {
                    label: t!("Commit summary"),
                    is_label_hidden: true,
                    placeholder: t!("Summary (required)"),
                    size: ControlSize::Sm,
                    width: "100%",
                    has_spell_check: false,
                    value: now.summary.clone(),
                    on_change: move |summary| on_draft.call(CommitDraft { summary, ..draft.peek().clone() }),
                    on_key_down: move |event| on_key_down(event, ComposerField::Summary),
                    status,
                }
                IconButton { label: toggle_label, size: Size::Sm, aria_pressed: show_co_authors, on_click: toggle_co_authors,
                    if show_co_authors {
                        UserMinus { size: 16 }
                    } else {
                        UserPlus { size: 16 }
                    }
                }
            }
            TextArea {
                reference: body,
                control_class_name: "git-commit-body",
                label: t!("Commit description"),
                is_label_hidden: true,
                placeholder: t!("Description"),
                size: ControlSize::Sm,
                rows: 3,
                width: "100%",
                has_spell_check: false,
                value: now.description.clone(),
                on_change: move |description| on_draft.call(CommitDraft { description, ..draft.peek().clone() }),
                on_key_down: move |event| on_key_down(event, ComposerField::Description),
            }
            if show_co_authors {
                CoAuthorField {
                    auto_focus: co_open() && co_authors.is_empty(),
                    authors: co_authors,
                    disabled: committing,
                    on_submit: on_commit,
                    on_change: move |next| on_draft.call(CommitDraft { co_authors: Some(next), ..draft.peek().clone() }),
                }
            }
            Button {
                variant: ButtonVariant::Primary,
                class: "git-commit-submit",
                disabled: !can_submit,
                pending: committing,
                on_click: move |_| on_commit.call(()),
                title: "⌘↩",
                "{submit_label}"
            }
            if let Some(hint) = hint {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, justify: TextJustify::Center, r#as: "div", "{hint}" }
            }
        }
    }
}

#[component]
fn DiscardDialog(paths: Option<Vec<String>>, on_close: EventHandler<()>, on_confirm: EventHandler<Vec<String>>) -> Element {
    let title = match paths.as_deref() {
        Some([path]) => t!("Discard changes to {paths}", paths = path.clone()),
        paths => t!("Discard changes to {pathsCount, plural, one {# file} other {# files}}", pathsCount = paths.map_or(0, <[String]>::len) as i64),
    };
    rsx! {
        ConfirmDialog {
            open: paths.is_some(),
            danger: true,
            confirm_label: t!("Discard changes"),
            on_close,
            title,
            message: rsx! { {t!("The current files move to the Trash and go back to their content in the last commit.")} },
            on_confirm: move |()| {
                if let Some(paths) = paths.clone() {
                    on_confirm.call(paths);
                }
            },
        }
    }
}

#[component]
pub fn ChangesDetail(
    repository: GitRepositoryValue,
    selection: Option<ChangesSelection>,
    view: DiffView,
    on_view: EventHandler<DiffView>,
    report: Report,
) -> Element {
    match selection {
        Some(ChangesSelection::Stash) if repository.stash.is_some() => rsx! { StashDetail { repository, view, on_view, report } },
        Some(ChangesSelection::Files(paths)) if paths.len() > 1 => rsx! { MultipleFiles { repository, paths, report } },
        Some(ChangesSelection::File(path)) => {
            let file = repository.files.iter().find(|file| file.path == path).cloned();
            rsx! {
                for file in file {
                    WorkingDiff { key: "{file.path}", repository: repository.clone(), file, view, on_view, report }
                }
            }
        }
        _ => rsx! {},
    }
}

#[component]
fn WorkingDiff(repository: GitRepositoryValue, file: GitChangedFile, view: DiffView, on_view: EventHandler<DiffView>, report: Report) -> Element {
    let desk = use_desk(report);
    let args = GitDiffArgs {
        source: GitDiffSource::Working,
        path: file.path.clone(),
        old_path: None,
        hide_whitespace: view.hide_whitespace.then_some(true),
        force: None,
    };
    let diff = use_git_diff(Some(args), repository.stamp.clone());
    let on_include = use_callback({
        let path = file.path.clone();
        move |IncludeLines { lines, include, version }: IncludeLines| {
            let path = path.clone();
            let key = format!("{}:{path}", GIT_INTENTS.include_lines);
            desk.run_keyed(GIT_INTENTS.include_lines, GitIncludeLinesArgs { path, version, lines, include }, &key);
        }
    });
    let on_discard = use_callback({
        let path = file.path.clone();
        move |DiscardLines { lines, version }: DiscardLines| {
            let path = path.clone();
            let key = format!("{}:{path}", GIT_INTENTS.discard_lines);
            desk.run_keyed(GIT_INTENTS.discard_lines, GitDiscardLinesArgs { path, version, lines }, &key);
        }
    });
    let on_open_submodule = use_callback(move |path: String| desk.run(GIT_INTENTS.add_repository, GitAddRepositoryArgs { path }));
    let shell = shell::bridge().filter(|_| file.status != GitFileStatus::Deleted);
    let full = absolute(&repository.id, &file.path);
    let resolve = file.conflict.as_ref().map(|conflict| {
        let side = |label: &str, side: GitConflictSide| {
            let path = file.path.clone();
            MenuItem::new(label.to_owned(), move || {
                let key = format!("{}:{path}", GIT_INTENTS.resolve_conflict);
                desk.run_keyed(GIT_INTENTS.resolve_conflict, GitResolveConflictArgs { path: path.clone(), side }, &key);
            })
        };
        vec![side(&conflict.ours_label, GitConflictSide::Ours), side(&conflict.theirs_label, GitConflictSide::Theirs)]
    });
    let copied = file.path.clone();
    let mut items = vec![MenuItem::new(t!("Copy path"), move || write_clipboard(&copied)).divider(file.conflict.is_some())];
    if let Some(shell) = shell.clone() {
        let (opener, target, shown) = (shell.clone(), full.clone(), full.clone());
        items.push(MenuItem::new(t!("Show in Finder"), move || reveal(&shell, &shown)));
        items.push(MenuItem::new(t!("Open in default app"), move || open_in_app(&opener, target.clone())));
    }
    let on_open_file = use_callback({
        let shell = shell.clone();
        move |()| {
            if let Some(shell) = &shell {
                open_in_app(shell, full.clone());
            }
        }
    });
    let locked = repository.busy.is_some() || repository.conflict.is_some();
    rsx! {
        DiffPane {
            path: file.path.clone(),
            title: rsx! {
                StatusMark { status: file.status, label: file.status_label.clone() }
                FileName { path: file.path.clone(), old_path: file.old_path.clone() }
            },
            query: diff.query,
            on_show_large: diff.show_large,
            view,
            on_view,
            actions: rsx! {
                if let Some(resolve) = resolve {
                    Menu {
                        align: MenuAlign::Right,
                        items: resolve,
                        trigger: move |MenuTrigger { open, .. }| rsx! {
                            Button { size: Size::Sm, on_click: move |_| open.call(()), {t!("Resolve conflict")} }
                        },
                    }
                }
                Menu {
                    align: MenuAlign::Right,
                    items,
                    trigger: move |MenuTrigger { open, .. }| rsx! {
                        IconButton { label: t!("File menu"), size: Size::Sm, on_click: move |_| open.call(()), MoreHorizontal { size: 16 } }
                    },
                }
            },
            on_open_file: shell.is_some().then_some(on_open_file),
            on_open_submodule,
            on_include: (!locked).then_some(on_include),
            on_discard: (!locked).then_some(on_discard),
        }
    }
}

#[component]
fn MultipleFiles(repository: GitRepositoryValue, paths: Vec<String>, report: Report) -> Element {
    let desk = use_desk(report);
    let mut discarding = use_signal(|| None::<Vec<String>>);
    let known: HashSet<&str> = paths.iter().map(String::as_str).collect();
    let chosen: Vec<&GitChangedFile> = repository.files.iter().filter(|file| known.contains(file.path.as_str())).collect();
    let busy = repository.busy.is_some();
    let locked = busy || repository.conflict.is_some();
    let included = chosen.iter().filter(|file| file.included != GitInclusion::None).count();
    let description = match included {
        0 => t!("All excluded from the commit."),
        _ if included == chosen.len() => t!("All included in the commit."),
        _ => t!("{included} included in the commit.", included = included as i64),
    };
    let include = move |paths: &[String], include: bool| desk.run(GIT_INTENTS.include, GitIncludeArgs { paths: Some(paths.to_vec()), include });
    let (added, removed, discarded) = (paths.clone(), paths.clone(), paths.clone());
    rsx! {
        div { class: "git-panel",
            EmptyState {
                is_compact: true,
                icon: rsx! { Files { size: 24 } },
                title: rsx! { {t!("{chosenCount, plural, one {# file} other {# files}} selected", chosenCount = chosen.len() as i64)} },
                description: rsx! { "{description}" },
                actions: rsx! {
                    Button { disabled: locked, on_click: move |_| include(&added, true), {t!("Include in commit")} }
                    Button { disabled: locked, on_click: move |_| include(&removed, false), {t!("Exclude from commit")} }
                    Button { disabled: busy, on_click: move |_| discarding.set(Some(discarded.clone())), {t!("Discard changes…")} }
                },
            }
            DiscardDialog {
                paths: discarding(),
                on_close: move |()| discarding.set(None),
                on_confirm: move |paths| desk.run(GIT_INTENTS.discard, GitDiscardArgs { paths }),
            }
        }
    }
}

fn remote_verb(kind: GitRemoteActionKind) -> String {
    match kind {
        GitRemoteActionKind::None => String::new(),
        GitRemoteActionKind::Fetch => t!("Fetch"),
        GitRemoteActionKind::Pull => t!("Pull"),
        GitRemoteActionKind::Push => t!("Push"),
        GitRemoteActionKind::Publish => t!("Publish"),
    }
}

fn remote_intent(kind: GitRemoteActionKind) -> &'static str {
    match kind {
        GitRemoteActionKind::Pull => GIT_INTENTS.pull,
        GitRemoteActionKind::Fetch => GIT_INTENTS.fetch,
        GitRemoteActionKind::None | GitRemoteActionKind::Push | GitRemoteActionKind::Publish => GIT_INTENTS.push,
    }
}

fn remote_text(remote: &GitRemoteAction) -> String {
    let ahead = if remote.ahead > 0 { t!("{ahead, plural, one {# commit} other {# commits}} to push · ", ahead = remote.ahead) } else { String::new() };
    let behind = if remote.behind > 0 { t!("{behind, plural, one {# commit} other {# commits}} to pull · ", behind = remote.behind) } else { String::new() };
    format!("{ahead}{behind}{}", remote.detail)
}

#[component]
fn NoChanges(repository: GitRepositoryValue, report: Report, on_show_history: EventHandler<()>) -> Element {
    let desk = use_desk(report);
    let remote = &repository.remote;
    let kind = remote.kind;
    let remote_icon = match kind {
        GitRemoteActionKind::Pull => rsx! { ArrowDown { size: 16 } },
        GitRemoteActionKind::Push => rsx! { ArrowUp { size: 16 } },
        GitRemoteActionKind::Publish => rsx! { UploadCloud { size: 16 } },
        GitRemoteActionKind::Fetch | GitRemoteActionKind::None => rsx! { RefreshCw { size: 16 } },
    };
    let last = match &repository.last_commit {
        None => t!("No commits yet."),
        Some(commit) => t!("Last commit · {summary}", summary = commit.summary.clone()),
    };
    let id = repository.id.clone();
    rsx! {
        div { class: "git-panel", "data-align": "start",
            Heading { level: 3, {t!("No local changes")} }
            Text { color: TextColor::Secondary, {t!("Files you edit show up here. Here are some things to do in the meantime.")} }
            List { class: "git-suggests", has_dividers: true,
                if kind != GitRemoteActionKind::None && remote.enabled {
                    ListItem {
                        start_content: rsx! { span { class: "git-suggest-icon", {remote_icon} } },
                        label: rsx! { "{remote.label}" },
                        description: rsx! { {remote_text(remote)} },
                        end_content: rsx! {
                            Button {
                                size: Size::Sm,
                                variant: if kind == GitRemoteActionKind::Fetch { ButtonVariant::Default } else { ButtonVariant::Primary },
                                disabled: repository.busy.is_some(),
                                on_click: move |_| desk.act_plain(remote_intent(kind)),
                                {remote_verb(kind)}
                            }
                        },
                    }
                }
                ListItem {
                    start_content: rsx! { span { class: "git-suggest-icon", History { size: 16 } } },
                    label: rsx! { {t!("View history")} },
                    description: rsx! { "{last}" },
                    end_content: rsx! { Button { size: Size::Sm, on_click: move |_| on_show_history.call(()), {t!("Open")} } },
                }
                if let Some(shell) = shell::bridge() {
                    ListItem {
                        start_content: rsx! { span { class: "git-suggest-icon", FolderOpen { size: 16 } } },
                        label: rsx! { {t!("Show in Finder")} },
                        description: rsx! { "{id}" },
                        end_content: rsx! { Button { size: Size::Sm, on_click: move |_| reveal(&shell, &id), {t!("Open")} } },
                    }
                }
            }
        }
    }
}

#[component]
fn StashDetail(repository: GitRepositoryValue, view: DiffView, on_view: EventHandler<DiffView>, report: Report) -> Element {
    let desk = use_desk(report);
    let stash = repository.stash.clone().unwrap_or_default();
    let mut path = use_signal(|| stash.files.first().map(|file| file.path.clone()));
    let mut dropping = use_signal(|| false);
    let at = stash.files.iter().position(|file| Some(&file.path) == path.read().as_ref()).or_else(|| (!stash.files.is_empty()).then_some(0));
    let selected = at.map(|at| stash.files[at].path.clone());
    let args = selected.clone().map(|path| GitDiffArgs {
        source: GitDiffSource::Stash,
        path,
        old_path: None,
        hide_whitespace: view.hide_whitespace.then_some(true),
        force: None,
    });
    let diff = use_git_diff(args, repository.stamp.clone());
    let paths: Vec<String> = stash.files.iter().map(|file| file.path.clone()).collect();
    let keys = use_list_keys(stash.files.len(), at, move |index| path.set(Some(paths[index].clone())));
    let busy = repository.busy.is_some();
    let dirty = !repository.files.is_empty();
    let count = stash.files.len();
    let editor = match selected {
        None => rsx! { Empty { title: t!("No stashed files.") } },
        Some(path) => rsx! {
            for path in [path] {
                DiffPane {
                    key: "{path}",
                    title: rsx! { FileName { path: path.clone() } },
                    path: path.clone(),
                    query: diff.query,
                    on_show_large: diff.show_large,
                    view,
                    on_view,
                }
            }
        },
    };
    rsx! {
        Workbench {
            label: t!("Stashed changes"),
            editor,
            inspector: rsx! {
                div { class: "git-inspector-head",
                    div { class: "git-inspector-title",
                        span { class: "git-inspector-icon", Archive { size: 16 } }
                        Heading { level: 3, class: "git-detail-title", "{stash.label}" }
                    }
                    if dirty {
                        Banner {
                            status: BannerStatus::Info,
                            title: rsx! { {t!("You can't restore while you have uncommitted changes. Commit or discard them first.")} },
                        }
                    }
                }
                div { class: "git-inspector-files",
                    div { class: "git-inspector-caption",
                        Text { r#type: TextType::Label, {t!("Stashed files")} }
                        Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, "{count}" }
                    }
                    div {
                        class: "git-inspector-list git-listbox",
                        role: "listbox",
                        "aria-label": t!("Stashed files"),
                        tabindex: 0,
                        onmounted: keys.reference.mount(),
                        onkeydown: keys.on_key_down,
                        for (index , file) in stash.files.into_iter().enumerate() {
                            Item {
                                key: "{file.path}",
                                r#as: "div",
                                role: "option",
                                "aria-selected": "{at == Some(index)}",
                                is_selected: at == Some(index),
                                density: ItemDensity::Compact,
                                class: "git-file",
                                on_click: {
                                    let target = file.path.clone();
                                    move |_| path.set(Some(target.clone()))
                                },
                                label: rsx! { FileName { path: file.path.clone() } },
                                label_lines: 1,
                                end_content: rsx! {
                                    Text { r#type: TextType::Supporting, color: TextColor::Secondary, class: "git-file-note", "{file.status_label}" }
                                },
                            }
                        }
                    }
                }
                div { class: "git-inspector-actions",
                    Button {
                        variant: ButtonVariant::Primary,
                        size: Size::Sm,
                        disabled: busy || dirty,
                        on_click: move |_| desk.run(GIT_INTENTS.restore_stash, NoArgs),
                        {t!("Restore")}
                    }
                    Button { size: Size::Sm, disabled: busy, on_click: move |_| dropping.set(true), {t!("Discard…")} }
                }
            },
        }
        ConfirmDialog {
            open: dropping(),
            title: t!("Discard stashed changes"),
            confirm_label: t!("Discard"),
            danger: true,
            on_close: move |()| dropping.set(false),
            message: rsx! { {t!("This deletes the stashed changes. You can't undo this.")} },
            on_confirm: move |()| desk.run(GIT_INTENTS.drop_stash, NoArgs),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::parts::list_step;
    use crate::samples::{changed_file, repository};

    fn files(paths: &[&str]) -> Vec<GitChangedFile> {
        paths.iter().map(|path| changed_file(path)).collect()
    }

    fn many(paths: &[&str]) -> ChangesSelection {
        ChangesSelection::Files(paths.iter().map(|path| path.to_string()).collect())
    }

    #[test]
    fn 원본의_파일_고르기와_같은_차례로_알린다() {
        let cases: Vec<Value> = serde_json::from_str(include_str!("../tests/golden/files.json")).unwrap();
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        for case in &cases {
            let files: Vec<GitChangedFile> = case["files"]
                .as_array()
                .unwrap()
                .iter()
                .map(|file| GitChangedFile { included: serde_json::from_value(file[1].clone()).unwrap(), ..changed_file(file[0].as_str().unwrap()) })
                .collect();
            let mut selection = match case["start"]["kind"].as_str() {
                None => None,
                Some("stash") => Some(ChangesSelection::Stash),
                Some(_) => Some(ChangesSelection::File(text(&case["start"]["path"]))),
            };
            let mut anchor = None::<String>;
            for entry in case["steps"].as_array().unwrap() {
                let step = entry["step"].as_array().unwrap();
                let picked = selected_paths(selection.as_ref()).to_vec();
                let mut events = Vec::new();
                let mut next = None;
                let name = text(&step[1]);
                match step[0].as_str().unwrap() {
                    "click" => {
                        let pick = pick(&files, &picked, anchor.as_deref(), &name, step[2] == true, step[3] == true);
                        if pick.anchors {
                            anchor = Some(name);
                        }
                        events.push(json!(["select", selected_paths(Some(&pick.selection))]));
                        events.extend(pick.opens.then(|| json!(["open"])));
                        next = Some(pick.selection);
                    }
                    "menu" => {
                        let paths = menu_paths(&files, &picked.iter().cloned().collect(), &name);
                        if paths.len() == 1 && !picked.contains(&name) {
                            events.push(json!(["select", [name]]));
                            next = Some(ChangesSelection::File(name));
                        }
                        events.push(json!(["paths", paths]));
                    }
                    _ => {
                        if let Some(at) = list_step(&name, false, focused_at(&files, &picked, anchor.as_deref()), files.len(), 10) {
                            anchor = Some(files[at].path.clone());
                            events.push(json!(["select", [files[at].path]]));
                            next = Some(ChangesSelection::File(files[at].path.clone()));
                        } else if name == "Enter" && !picked.is_empty() {
                            events.push(json!(["open"]));
                        } else if name == " " && !picked.is_empty() && case["busy"] == false {
                            let (paths, include) = include_picked(&files, &picked);
                            events.push(json!([GIT_INTENTS.include, { "paths": paths, "include": include }]));
                        }
                    }
                }
                assert_eq!(json!(events), entry["events"], "{entry}");
                selection = next.or(selection);
            }
        }
    }

    #[test]
    fn 시프트로_고르면_닻부터_그_줄까지_고른다() {
        let files = files(&["a", "b", "c", "d"]);
        assert_eq!(pick_range(&files, "c", "a"), Some(many(&["a", "b", "c"])));
        assert_eq!(pick_range(&files, "b", "b"), Some(ChangesSelection::File("b".to_owned())));
        assert_eq!(pick_range(&files, "없음", "b"), None);
    }

    #[test]
    fn 커맨드로_고르면_하나씩_더하고_뺀다() {
        let files = files(&["a", "b", "c"]);
        let picked = |paths: &[&str]| paths.iter().map(|path| path.to_string()).collect::<Vec<_>>();
        assert_eq!(pick_toggle(&files, &picked(&["c"]), "a"), many(&["a", "c"]));
        assert_eq!(pick_toggle(&files, &picked(&["a", "c"]), "a"), ChangesSelection::File("c".to_owned()));
        assert_eq!(pick_toggle(&files, &picked(&["a"]), "a"), ChangesSelection::File("a".to_owned()));
    }

    #[test]
    fn 메뉴는_고른_줄_위에서만_모두를_대상으로_한다() {
        let files = files(&["a", "b", "c"]);
        let picked: HashSet<String> = ["c", "a"].map(str::to_owned).into();
        assert_eq!(menu_paths(&files, &picked, "c"), ["a", "c"]);
        assert_eq!(menu_paths(&files, &picked, "b"), ["b"]);
    }

    #[test]
    fn 열쇠가_시작하는_줄은_닻이고_없으면_처음_고른_줄이다() {
        let files = files(&["a", "b", "c"]);
        let picked = ["b".to_owned(), "c".to_owned()];
        assert_eq!(focused_at(&files, &picked, Some("c")), Some(2));
        assert_eq!(focused_at(&files, &picked, Some("a")), Some(1));
        assert_eq!(focused_at(&files, &[], Some("a")), None);
    }

    #[test]
    fn 사라진_파일은_고름에서_빠지고_빈_고름은_첫_파일이_된다() {
        let mut value = repository();
        value.files = files(&["a", "b"]);
        let first = Some(ChangesSelection::File("a".to_owned()));
        assert_eq!(kept_selection(&value, None), first);
        assert_eq!(kept_selection(&value, Some(&ChangesSelection::File("없음".to_owned()))), first);
        assert_eq!(kept_selection(&value, Some(&ChangesSelection::File("b".to_owned()))), Some(ChangesSelection::File("b".to_owned())));
        assert_eq!(kept_selection(&value, Some(&many(&["b", "없음"]))), Some(ChangesSelection::File("b".to_owned())));
        assert_eq!(kept_selection(&value, Some(&many(&["b", "a"]))), Some(many(&["b", "a"])));
        assert_eq!(kept_selection(&value, Some(&ChangesSelection::Stash)), first);
        value.files.clear();
        assert_eq!(kept_selection(&value, Some(&many(&["b"]))), None);
    }

    #[test]
    fn 커밋은_제목이_있고_바쁘지_않을_때만_된다() {
        let mut value = repository();
        value.can_commit = true;
        let draft = |summary: &str, amend| CommitDraft { summary: summary.to_owned(), amend, ..CommitDraft::default() };
        assert!(can_submit(&value, &draft("고침", false)));
        assert!(!can_submit(&value, &draft("  ", false)));
        value.can_commit = false;
        assert!(!can_submit(&value, &draft("고침", false)));
        assert!(can_submit(&value, &draft("고침", true)));
        value.busy = Some("커밋하는 중".to_owned());
        assert!(!can_submit(&value, &draft("고침", true)));
    }

    #[test]
    fn 커밋_인자는_그림과_빈_칸을_보내지_않는다() {
        let person = GitIdentity { name: "가".to_owned(), email: "a@example.com".to_owned(), avatar: Some("a.png".to_owned()) };
        let draft = CommitDraft { summary: "고침".to_owned(), co_authors: Some(vec![person]), ..CommitDraft::default() };
        let expected = json!({ "summary": "고침", "description": "", "coAuthors": [{ "name": "가", "email": "a@example.com" }] });
        assert_eq!(jskit::json::to_value(draft.args()), expected);
        let amend = CommitDraft { summary: "고침".to_owned(), amend: true, co_authors: Some(Vec::new()), ..CommitDraft::default() };
        assert_eq!(jskit::json::to_value(amend.args()), json!({ "summary": "고침", "description": "", "amend": true }));
    }
}
