use std::collections::HashSet;
use std::rc::Rc;

use futures::future::LocalBoxFuture;
use shared_protocol::{
    IDArgs, Intent, SessionChangesScopeArgs, SessionChangesWatchArgs, SessionFileDiffArgs, SessionGitActionArgs, SessionGitActionKind, SessionReviewAddArgs,
    SessionReviewEditArgs, SessionReviewRemoveArgs, intents, session_changes_topic,
};
use shared_session::{
    ChangedFile, ChangedFileStatus, ChangesScope, DiffLine, DiffLineKind, ReviewComment, ReviewSide, SessionChangesParser, SessionChangesState, review_anchor,
    review_anchor_key, review_where,
};
use ui_base::prelude::*;
use ui_kit::icons::{ChevronDown, FileDiff, GitCommitHorizontal, MessageSquare, Pencil, X};
use ui_kit::{
    Button, ButtonVariant, Empty, IconButton, InlineError, Menu, MenuItem, MenuTrigger, Size, Spinner, TabOption, Tabs, TabsVariant, TextArea, VirtualItem,
    VirtualList,
};

use crate::code::DiffLineRow;
use crate::diff_layout::{SplitRow, split_rows};
use crate::files_tab::FilesTab;
use crate::local::file_name;
use crate::panels::{PanelRow, PanelToggleButton};
use crate::review_state::{DiffLayout, ReviewTab, review_state, use_review_state};
use crate::use_session::use_session_intent;

type Changes = Rc<SessionChangesState>;

fn use_changes(session_id: &str, active: bool) -> Option<Changes> {
    let intent = use_session_intent();
    let viewer = use_id();
    let id = session_id.to_owned();
    use_layout((intent.0.core(), id.clone(), active), move || {
        let watch = move |on: bool| {
            intent.send::<intents::SessionChangesWatch>(SessionChangesWatchArgs { id: id.clone(), viewer: viewer.clone(), on });
        };
        active.then(|| {
            watch(true);
            move || watch(false)
        })
    });
    use_topic::<Changes>(session_changes_topic(session_id))()
}

fn report(call: LocalBoxFuture<'static, Result<()>>, mut error: Signal<Option<String>>) {
    spawn(async move {
        if let Err(failure) = call.await {
            error.set(Some(error_message(&failure)));
        }
    });
}

#[component]
pub fn ReviewToggle(session_id: String, active: bool) -> Element {
    let changes = use_changes(&session_id, active);
    let review = use_review_state(&session_id);
    let count = changes.map_or(0, |changes| changes.files.len());
    rsx! {
        PanelToggleButton {
            label: t!("Changes panel"), pressed: review.open, icon: rsx! { FileDiff { size: 14 } },
            on_toggle: move |()| review_state(&session_id).toggle(),
            extra: (count > 0).then(|| rsx! { span { class: "ss-digits", "{count}" } }),
        }
    }
}

#[component]
pub fn ReviewPanel(session_id: String, is_running: bool, active: bool) -> Element {
    let review = use_review_state(&session_id);
    let changes = use_changes(&session_id, active);
    let state = review_state(&session_id);
    let closed = state.clone();
    let counted = changes.as_ref().filter(|changes| !changes.files.is_empty());
    let stamp = changes.as_ref().map(|changes| changes.stamp.clone()).unwrap_or_default();
    let available = changes.clone().filter(|changes| changes.available);
    let tabs = vec![TabOption::new(ReviewTab::Changes, t!("Changes")), TabOption::new(ReviewTab::File, t!("Files"))];
    rsx! {
        aside { class: "ss-review",
            div { class: "ss-review-head",
                Tabs { id: "review-{session_id}", options: tabs, value: review.tab, on_change: move |tab| state.set(|review| review.tab = tab) }
                if let Some(changes) = counted {
                    span { class: "ss-digits ss-review-counts",
                        span { "data-added": "true", "+" "{changes.added}" }
                        " "
                        span { "data-removed": "true", "−" "{changes.removed}" }
                    }
                }
                span { class: "spacer" }
                IconButton { label: t!("Close"), on_click: move |_| closed.close(), X { size: 14 } }
            }
            if review.tab == ReviewTab::File {
                FilesTab { session_id, stamp }
            } else {
                if let Some(changes) = available {
                    ChangesToolbar { session_id: session_id.clone(), changes, is_running, layout: review.layout }
                }
                ChangesView { session_id, changes, selected_path: review.selected_path, is_running, layout: review.layout }
            }
        }
    }
}

#[component]
fn ChangesToolbar(session_id: String, changes: Changes, is_running: bool, layout: DiffLayout) -> Element {
    let intent = use_session_intent();
    let mut error = use_signal(|| None::<String>);
    let options = changes.scope_options.clone().unwrap_or_default();
    let scope = changes.scope.clone().unwrap_or(ChangesScope::Base);
    let current = options.iter().find(|option| option.value == scope).or(options.first()).cloned();
    let items: Vec<MenuItem> = options
        .into_iter()
        .enumerate()
        .map(|(index, option)| {
            let checked = current.as_ref().is_some_and(|current| current.value == option.value);
            let args = SessionChangesScopeArgs { id: session_id.clone(), scope: option.value.to_string() };
            let item = MenuItem::new(option.label, move || report(intent.call::<intents::SessionChangesScope>(args.clone()), error)).checked(checked);
            if index == 2 { item.section(t!("Commits")) } else { item }
        })
        .collect();
    let uncommitted = changes.uncommitted.unwrap_or(0);
    let commit_label = if uncommitted > 0 {
        t!(
            "The session commits {uncommitted, plural, one {# uncommitted file} other {# uncommitted files}}",
            uncommitted = uncommitted,
            uncommitted2 = uncommitted
        )
    } else {
        t!("No changes to commit")
    };
    let mut scope_label = use_signal(String::new);
    let label = current.map_or_else(|| t!("Changes"), |current| current.label);
    if *scope_label.peek() != label {
        scope_label.set(label);
    }
    let layouts = vec![TabOption::new(DiffLayout::Unified, t!("Unified")), TabOption::new(DiffLayout::Split, t!("Side by side"))];
    let state = review_state(&session_id);
    let commit = SessionGitActionArgs { id: session_id.clone(), action: SessionGitActionKind::Commit };
    rsx! {
        div { class: "ss-review-toolbar",
            Menu {
                items,
                trigger: move |menu: MenuTrigger| rsx! {
                    Button { size: Size::Sm, class: "ss-review-scope-button", title: t!("Compare against"), on_click: move |_| menu.open.call(()),
                        span { class: "truncate", "{scope_label}" }
                        ChevronDown { size: 12 }
                    }
                },
            }
            span { class: "spacer" }
            Tabs {
                id: "review-layout-{session_id}", variant: TabsVariant::Segmented, options: layouts, value: layout,
                on_change: move |layout| state.set(|review| review.layout = layout),
            }
            IconButton {
                label: commit_label, disabled: !is_running || uncommitted == 0,
                on_click: move |_| {
                    let key = format!("session.gitAction:{}", commit.id);
                    report(intent.call_keyed::<intents::SessionGitAction>(commit.clone(), &key), error);
                },
                GitCommitHorizontal { size: 14 }
            }
            if let Some(message) = error() {
                div { class: "ss-review-toolbar-error", InlineError { message, on_dismiss: move |()| error.set(None) } }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct PickedLine {
    path: String,
    line: Option<i64>,
    side: ReviewSide,
    line_text: String,
}

#[component]
fn ChangesView(session_id: String, changes: Option<Changes>, selected_path: Option<String>, is_running: bool, layout: DiffLayout) -> Element {
    let intent = use_session_intent();
    let mut picked = use_signal(|| None::<PickedLine>);
    let mut draft = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let id = session_id.clone();
    let add = use_callback(move |()| {
        let Some(line) = picked.peek().clone().filter(|_| !jskit::text::trim(&draft.peek()).is_empty()) else { return };
        let PickedLine { path, line, side, line_text } = line;
        let args = SessionReviewAddArgs { id: id.clone(), path, line, side: Some(side), line_text, text: draft() };
        let call = intent.call::<intents::SessionReviewAdd>(args);
        spawn(async move {
            match call.await {
                Ok(()) => {
                    draft.set(String::new());
                    picked.set(None);
                }
                Err(failure) => error.set(Some(error_message(&failure))),
            }
        });
    });

    let Some(changes) = changes else {
        return rsx! {
            div { class: "empty ss-placeholder-reveal", Spinner {} }
        };
    };
    if !changes.available {
        return rsx! {
            Empty { title: t!("Can't collect changes."), hint: t!("This session's folder isn't a Git repository.") }
        };
    }
    let selected = changes.files.iter().find(|file| Some(&file.path) == selected_path.as_ref()).or(changes.files.first()).cloned();
    let selected_path = selected.as_ref().map(|file| file.path.clone());
    let comment_count = changes.comments.len();
    let footer = if is_running { t!("Sent together as one message.") } else { t!("The session has ended, so these can't be sent.") };
    let (drafted, submitted) = (session_id.clone(), session_id.clone());
    rsx! {
        if changes.files.is_empty() {
            Empty { title: t!("No changes yet."), hint: t!("Files the session edits show up here.") }
        } else {
            div { class: "scroll ss-review-files", role: "listbox",
                for file in changes.files.iter().cloned() {
                    FileRow {
                        key: "{file.path}",
                        selected: Some(&file.path) == selected_path.as_ref(),
                        comments: changes.comments.iter().filter(|comment| comment.path == file.path).count(),
                        on_select: {
                            let (state, path) = (review_state(&session_id), file.path.clone());
                            move |()| {
                                state.set(|review| review.selected_path = Some(path.clone()));
                                picked.set(None);
                            }
                        },
                        file,
                    }
                }
            }
            for file in selected {
                FileDiffView { key: "{file.path}", session_id: session_id.clone(), file, changes: changes.clone(), picked, layout }
            }
        }
        if let Some(message) = error() {
            div { class: "ss-review-dock", InlineError { message, on_dismiss: move |()| error.set(None) } }
        }
        if let Some(line) = picked() {
            div { class: "ss-review-dock",
                div { class: "ss-review-where truncate",
                    {review_where(&line.path, line.line, Some(line.side))}
                    if !jskit::text::trim(&line.line_text).is_empty() {
                        code { {jskit::text::trim(&line.line_text)} }
                    }
                }
                TextArea {
                    auto_focus: true, rows: 2, value: draft(), on_change: move |text| draft.set(text), placeholder: t!("Comment on this line"),
                    on_key_down: move |event: KeyboardEvent| {
                        if event.is_composing() {
                            return;
                        }
                        if event.key() == Key::Enter && event.modifiers().meta() {
                            event.prevent_default();
                            add.call(());
                        }
                        if event.key() == Key::Escape {
                            event.halt();
                            picked.set(None);
                        }
                    },
                }
                div { class: "hstack",
                    span { class: "caption", {t!("⌘⏎ add")} }
                    span { class: "spacer" }
                    Button { variant: ButtonVariant::Ghost, size: Size::Sm, on_click: move |_| picked.set(None), {t!("Cancel")} }
                    Button { size: Size::Sm, on_click: move |_| add.call(()), disabled: jskit::text::trim(&draft.read()).is_empty(), {t!("Add comment")} }
                }
            }
        }
        if comment_count > 0 {
            div { class: "ss-review-dock",
                div { class: "ss-review-comments scroll",
                    for comment in changes.comments.iter().cloned() {
                        CommentRow { key: "{comment.id}", session_id: session_id.clone(), comment, error }
                    }
                }
                div { class: "hstack",
                    span { class: "caption", "{footer}" }
                    span { class: "spacer" }
                    Button {
                        variant: ButtonVariant::Ghost, size: Size::Sm, disabled: !is_running,
                        title: t!("Adds them to the start of the input without sending. Add to them and send yourself."),
                        on_click: move |_| {
                            let key = format!("session.review.draft:{drafted}");
                            report(intent.call_keyed::<intents::SessionReviewDraft>(IDArgs { id: drafted.clone() }, &key), error);
                        },
                        {t!("Put in input")}
                    }
                    Button {
                        variant: ButtonVariant::Primary, size: Size::Sm, disabled: !is_running,
                        on_click: move |_| {
                            let key = format!("session.review.submit:{submitted}");
                            report(intent.call_keyed::<intents::SessionReviewSubmit>(IDArgs { id: submitted.clone() }, &key), error);
                        },
                        {t!("Send {commentsCount, plural, one {# comment} other {# comments}}", commentsCount = comment_count)}
                    }
                }
            }
        }
    }
}

#[component]
fn FileRow(file: ChangedFile, selected: bool, comments: usize, on_select: EventHandler<()>) -> Element {
    let name = file_name(&file.path);
    let folder = file.path.trim_end_matches('/').strip_suffix(name.as_str()).unwrap_or_default().to_owned();
    rsx! {
        PanelRow {
            role: "option", aria_selected: "{selected}", is_selected: selected, title: file.path.clone(), on_activate: on_select, label_lines: 1,
            start_content: rsx! {
                span { class: "ss-review-status", "data-status": file.status.as_str(), {SessionChangesParser::status_label(file.status)} }
            },
            label: rsx! {
                span { class: "ss-review-folder", "{folder}" }
                "{name}"
            },
            end_content: rsx! {
                span { class: "hstack ss-review-file-end",
                    if comments > 0 {
                        span { class: "ss-review-mark", MessageSquare { size: 12 } "{comments}" }
                    }
                    span { class: "ss-digits ss-review-counts",
                        if file.is_binary {
                            {t!("Binary")}
                        } else {
                            span { "data-added": "true", "+" "{file.added}" }
                            " "
                            span { "data-removed": "true", "−" "{file.removed}" }
                        }
                    }
                }
            },
        }
    }
}

#[component]
fn CommentRow(session_id: String, comment: ReviewComment, error: Signal<Option<String>>) -> Element {
    let intent = use_session_intent();
    let mut error = error;
    let mut editing = use_signal(|| None::<String>);
    let (edited, removed) = ((session_id.clone(), comment.id.clone()), SessionReviewRemoveArgs { id: session_id, comment_id: comment.id.clone() });
    let save = use_callback(move |()| {
        let Some(text) = editing.peek().clone() else { return };
        let (id, comment_id) = edited.clone();
        let call = intent.call::<intents::SessionReviewEdit>(SessionReviewEditArgs { id, comment_id, text });
        spawn(async move {
            if let Err(failure) = call.await {
                error.set(Some(error_message(&failure)));
            }
            editing.set(None);
        });
    });
    let text = comment.text.clone();
    rsx! {
        div { class: "ss-review-comment",
            div { style: "flex: 1; min-width: 0;",
                div { class: "ss-review-where truncate", {review_where(&comment.path, comment.line, comment.side)} }
                if let Some(value) = editing() {
                    TextArea {
                        auto_focus: true, rows: 2, value, on_change: move |text| editing.set(Some(text)), placeholder: t!("Save empty to delete"),
                        on_key_down: move |event: KeyboardEvent| {
                            if event.is_composing() {
                                return;
                            }
                            if event.key() == Key::Enter && event.modifiers().meta() {
                                event.prevent_default();
                                save.call(());
                            }
                            if event.key() == Key::Escape {
                                event.halt();
                                editing.set(None);
                            }
                        },
                    }
                } else {
                    div { class: "ss-review-comment-text selectable", "{comment.text}" }
                }
            }
            if editing.read().is_none() {
                IconButton { size: Size::Xs, label: t!("Edit comment"), on_click: move |_| editing.set(Some(text.clone())), Pencil { size: 12 } }
            }
            IconButton {
                size: Size::Xs, label: t!("Delete comment"),
                on_click: move |_| report(intent.call::<intents::SessionReviewRemove>(removed.clone()), error),
                X { size: 12 }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
enum DiffRow {
    Line(DiffLine),
    Split(SplitRow),
}

#[component]
fn FileDiffView(session_id: String, file: ChangedFile, changes: Changes, picked: Signal<Option<PickedLine>>, layout: DiffLayout) -> Element {
    let mut picked = picked;
    let args = SessionFileDiffArgs { id: session_id.clone(), path: file.path.clone() };
    let diff = use_query_with::<Option<Rc<Vec<DiffLine>>>>(intents::SessionFileDiff::NAME, Some(args), changes.stamp.clone());
    let path = file.path.clone();
    let commented = use_memo(use_reactive!(|(changes, path)| {
        let on_file = changes.comments.iter().filter(|comment| comment.path == path);
        on_file.map(|comment| review_anchor_key(comment.side, comment.line)).collect::<HashSet<String>>()
    }));
    let state = review_state(&session_id);
    let data = diff.data();
    let loading = data.is_none();
    let lines = data.flatten().unwrap_or_default();
    let rows = use_memo(use_reactive!(|(lines, layout)| match layout {
        DiffLayout::Split => Rc::new(split_rows(&lines).into_iter().map(DiffRow::Split).collect::<Vec<_>>()),
        DiffLayout::Unified => Rc::new(lines.iter().cloned().map(DiffRow::Line).collect()),
    }));
    let shown = file.path.clone();
    let is_picked = use_callback(move |line: DiffLine| {
        let anchor = review_anchor(&line);
        picked.read().as_ref().is_some_and(|picked| {
            picked.path == shown && review_anchor_key(Some(picked.side), picked.line) == review_anchor_key(Some(anchor.side), anchor.line)
        })
    });
    let mark_of = move |line: &DiffLine| {
        let anchor = review_anchor(line);
        commented.read().contains(&review_anchor_key(Some(anchor.side), anchor.line)).then(|| "●".to_owned())
    };
    let shown = file.path.clone();
    let pick = use_callback(move |line: DiffLine| {
        let anchor = review_anchor(&line);
        picked.set(Some(PickedLine { path: shown.clone(), line: anchor.line, side: anchor.side, line_text: line.text }));
    });
    let cell = move |line: &Option<DiffLine>, side: ReviewSide| match line.clone() {
        None => rsx! { div { class: "ss-diff-line ss-review-line", "data-kind": "empty" } },
        Some(line) => rsx! {
            DiffLineRow {
                wrap: true, side, picked: is_picked.call(line.clone()), mark: mark_of(&line),
                on_click: { let line = line.clone(); move |()| pick.call(line.clone()) },
                line,
            }
        },
    };
    let title = match &file.old_path {
        Some(old) => format!("{old} → {}", file.path),
        None => file.path.clone(),
    };
    rsx! {
        div { class: "ss-review-body",
            div { class: "ss-review-file-head",
                button {
                    r#type: "button", class: "ss-path ss-path-link", title: t!("View whole file"), disabled: file.status == ChangedFileStatus::Deleted,
                    onclick: move |_| state.open_file(&file.path, None, None),
                    bdi { "{title}" }
                }
            }
            if let Some(message) = diff.error() {
                div { class: "ss-review-notice", InlineError { message } }
            } else if loading {
                div { class: "empty ss-placeholder-reveal", Spinner {} }
            } else if rows.read().is_empty() {
                Empty { title: if file.is_binary { t!("This is a binary file.") } else { t!("No line changes to show.") } }
            } else {
                VirtualList::<DiffRow> {
                    class: "code-surface ss-review-lines selectable", items: rows(), overscan: 20,
                    item_key: |row: VirtualItem<DiffRow>| match row.value() {
                        DiffRow::Line(line) => line.id.to_string(),
                        DiffRow::Split(row) => row.key.clone(),
                    },
                    estimate_size: |_| 20.0,
                    render: move |row: VirtualItem<DiffRow>| match row.value().clone() {
                        DiffRow::Line(line) if line.kind == DiffLineKind::Gap => rsx! { DiffLineRow { line, wrap: true, picked: false } },
                        DiffRow::Line(line) => rsx! {
                            DiffLineRow {
                                wrap: true, picked: is_picked.call(line.clone()), mark: mark_of(&line),
                                on_click: { let line = line.clone(); move |()| pick.call(line.clone()) },
                                line,
                            }
                        },
                        DiffRow::Split(SplitRow { gap: Some(line), .. }) => rsx! { DiffLineRow { line, wrap: true } },
                        DiffRow::Split(row) => rsx! {
                            div { class: "ss-split-row", {cell(&row.left, ReviewSide::Old)} {cell(&row.right, ReviewSide::New)} }
                        },
                    },
                }
            }
        }
    }
}
