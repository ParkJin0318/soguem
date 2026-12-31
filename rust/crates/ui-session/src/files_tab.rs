use std::collections::HashSet;
use std::rc::Rc;

use jskit::text;
use shared_protocol::{IDArgs, Intent, SessionFileArgs, SessionFileSaveArgs, intents};
use shared_session::{FileTreeKind, FileTreeNode, SessionFile, SessionFileSaveReply, SessionFileTree};
use ui_base::prelude::*;
use ui_kit::icons::{ChevronDown, ChevronRight, FileText, Folder, FolderTree, Pencil, X};
use ui_kit::ui::{focus_at_start, use_undo_steps};
use ui_kit::{Button, ButtonVariant, ConfirmDialog, Empty, IconButton, InlineError, Size, Spinner, TextField, VirtualItem, VirtualList};

use crate::code::highlighted;
use crate::local::{file_name, language_for_path};
use crate::panels::PanelRow;
use crate::review_state::{review_state, use_review_state};
use crate::use_session::use_session_intent;

#[component]
pub fn FilesTab(session_id: String, stamp: String) -> Element {
    let review = use_review_state(&session_id);
    let state = review_state(&session_id);
    let open_files = review.open_files.clone().unwrap_or_else(|| review.file_path.iter().cloned().collect());
    let show_tree = review.show_tree || review.file_path.is_none();
    let shown = review.file_path.clone().filter(|_| !show_tree);
    let toggled = state.clone();
    rsx! {
        div { class: "ss-file-tabs",
            IconButton { label: t!("File tree"), aria_pressed: show_tree, on_click: move |_| toggled.set(|review| review.show_tree = !show_tree),
                FolderTree { size: 14 }
            }
            div { class: "ss-file-tab-strip", role: "tablist", aria_label: t!("Open files"),
                for path in open_files {
                    FileTab { key: "{path}", session_id: session_id.clone(), selected: shown.as_ref() == Some(&path), path }
                }
            }
        }
        if show_tree {
            FileTreeView { session_id: session_id.clone(), stamp: stamp.clone() }
        }
        for path in shown {
            FileView {
                key: "{path}", session_id: session_id.clone(), stamp: stamp.clone(), line: review.file_line, line_end: review.file_line_end,
                nonce: review.file_nonce, path,
            }
        }
    }
}

#[component]
fn FileTab(session_id: String, path: String, selected: bool) -> Element {
    let state = review_state(&session_id);
    let name = file_name(&path);
    let (closed, closing) = (state.clone(), path.clone());
    let opening = path.clone();
    rsx! {
        span { class: "ss-file-tab", "data-selected": "{selected}", title: path,
            button {
                r#type: "button", role: "tab", aria_selected: "{selected}", class: "ss-file-tab-name",
                onclick: move |_| {
                    state.set(|review| {
                        review.file_path = Some(opening.clone());
                        review.show_tree = false;
                    });
                },
                "{name}"
            }
            button { r#type: "button", class: "ss-file-tab-close", aria_label: t!("Close {path} tab", path = name), onclick: move |_| closed.close_file(&closing),
                X { size: 12 }
            }
        }
    }
}

const TREE_ROW_HEIGHT: f64 = 28.0;

#[derive(Clone, Debug, PartialEq)]
struct TreeRow {
    name: String,
    path: String,
    is_directory: bool,
    depth: i64,
}

impl TreeRow {
    fn of(node: &FileTreeNode, depth: i64) -> Self {
        TreeRow { name: node.name.clone(), path: node.path.clone(), is_directory: node.kind == FileTreeKind::Directory, depth }
    }
}

fn matching_rows(nodes: &[FileTreeNode], query: &str, out: &mut Vec<TreeRow>) {
    for node in nodes {
        if node.kind == FileTreeKind::File && node.path.to_lowercase().contains(query) {
            out.push(TreeRow::of(node, 0));
        }
        matching_rows(node.children.as_deref().unwrap_or_default(), query, out);
    }
}

fn open_rows(nodes: &[FileTreeNode], expanded: &HashSet<String>, depth: i64, out: &mut Vec<TreeRow>) {
    for node in nodes {
        out.push(TreeRow::of(node, depth));
        if node.kind == FileTreeKind::Directory && expanded.contains(&node.path) {
            open_rows(node.children.as_deref().unwrap_or_default(), expanded, depth + 1, out);
        }
    }
}

#[component]
fn FileTreeView(session_id: String, stamp: String) -> Element {
    let tree = use_query_with::<SessionFileTree>(intents::SessionFileTree::NAME, Some(IDArgs { id: session_id.clone() }), stamp);
    let mut expanded = use_signal(HashSet::<String>::new);
    let mut filter = use_signal(String::new);
    let rows = use_memo(move || {
        let mut rows = Vec::new();
        let query = text::trim(&filter.read()).to_lowercase();
        tree.with(|tree| {
            let nodes = tree.map(|tree| tree.nodes.as_slice()).unwrap_or_default();
            if query.is_empty() { open_rows(nodes, &expanded.read(), 0, &mut rows) } else { matching_rows(nodes, &query, &mut rows) }
        });
        Rc::new(rows)
    });
    let truncated = tree.with(|tree| tree.map(|tree| tree.truncated));
    let activate = use_callback(move |row: TreeRow| {
        if !row.is_directory {
            review_state(&session_id).open_file(&row.path, None, None);
            return;
        }
        let mut expanded = expanded.write();
        if !expanded.remove(&row.path) {
            expanded.insert(row.path);
        }
    });
    rsx! {
        div { class: "ss-review-body",
            div { class: "ss-file-filter",
                TextField { size: Size::Sm, value: filter(), on_change: move |text| filter.set(text), placeholder: t!("Filter by file name") }
            }
            if let Some(message) = tree.error() {
                div { class: "ss-review-notice", InlineError { message } }
            } else if truncated.is_none() {
                div { class: "empty ss-placeholder-reveal", Spinner {} }
            } else if rows.read().is_empty() {
                Empty { title: if filter.read().is_empty() { t!("No files.") } else { t!("No matching files.") } }
            } else {
                VirtualList::<TreeRow> {
                    class: "ss-file-tree", items: rows(), overscan: 20, item_key: |row: VirtualItem<TreeRow>| row.path.clone(),
                    estimate_size: |_| TREE_ROW_HEIGHT,
                    render: move |item: VirtualItem<TreeRow>| {
                        let row = item.value().clone();
                        let (directory, open) = (row.is_directory, row.is_directory && expanded.read().contains(&row.path));
                        let label = if text::trim(&filter.read()).is_empty() { row.name.clone() } else { row.path.clone() };
                        rsx! {
                            PanelRow {
                                style: "padding-inline-start: {8 + row.depth * 16}px;", title: row.path.clone(),
                                aria_expanded: directory.then(|| open.to_string()),
                                start_content: rsx! {
                                    span { class: "ss-file-tree-icon",
                                        if !directory {
                                            span { class: "ss-file-tree-pad" }
                                            FileText { size: 14 }
                                        } else {
                                            if open { ChevronDown { size: 12 } } else { ChevronRight { size: 12 } }
                                            Folder { size: 14 }
                                        }
                                    }
                                },
                                label: rsx! { "{label}" },
                                on_activate: move |()| activate.call(row.clone()),
                            }
                        }
                    },
                }
            }
            if truncated == Some(true) {
                div { class: "caption ss-review-note", {t!("There are too many files, so only some are shown.")} }
            }
        }
    }
}

#[component]
fn FileView(session_id: String, path: String, stamp: String, line: Option<i64>, line_end: Option<i64>, nonce: i64) -> Element {
    let intent = use_session_intent();
    let args = SessionFileArgs { id: session_id.clone(), path: path.clone() };
    let file = use_query_with::<Rc<SessionFile>>(intents::SessionFile::NAME, Some(args), stamp);
    let mut draft = use_signal(|| None::<String>);
    let mut saving = use_signal(|| false);
    let mut conflict = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let lines = use_memo(move || {
        file.with(|file| {
            let mut lines: Vec<String> = file.map_or("", |file| file.content.as_str()).split('\n').map(str::to_owned).collect();
            lines.pop_if(|last| last.is_empty());
            Rc::new(lines)
        })
    });
    let language = language_for_path(Some(&path));
    let data = file.data();

    let edited = draft().zip(data.clone()).map(|(content, file)| SessionFileSaveArgs {
        id: session_id,
        path: path.clone(),
        content,
        base_stamp: file.stamp.clone(),
        force: None,
    });
    let save = move |force: bool| {
        let Some(args) = edited.clone() else { return };
        saving.set(true);
        error.set(None);
        let call = intent.call::<intents::SessionFileSave>(SessionFileSaveArgs { force: force.then_some(true), ..args });
        spawn(async move {
            match call.await {
                Ok(SessionFileSaveReply::Conflict { .. }) => conflict.set(true),
                Ok(SessionFileSaveReply::Saved { .. }) => {
                    draft.set(None);
                    file.refetch();
                }
                Err(failure) => error.set(Some(error_message(&failure))),
            }
            saving.set(false);
        });
    };
    let (mut save_clicked, mut save_pressed, mut save_forced) = (save.clone(), save.clone(), save);
    let focused = move |number: i64| line.is_some_and(|line| number >= line && number <= line_end.unwrap_or(line));
    let can_edit = data.as_ref().is_some_and(|file| !file.is_binary && !file.truncated);
    let truncated = data.as_ref().is_some_and(|file| file.truncated);
    let content = data.as_ref().map(|file| file.content.clone()).unwrap_or_default();
    let shown_path = data.as_ref().map_or_else(|| path.clone(), |file| file.path.clone());
    rsx! {
        div { class: "ss-review-body",
            div { class: "ss-review-file-head",
                span { class: "ss-path", title: path, bdi { "{shown_path}" } }
                span { class: "spacer" }
                if draft.read().is_some() {
                    Button { variant: ButtonVariant::Ghost, size: Size::Sm, on_click: move |_| draft.set(None), {t!("Cancel")} }
                    Button { variant: ButtonVariant::Primary, size: Size::Sm, pending: saving(), on_click: move |_| save_clicked(false), {t!("Save")} }
                } else if can_edit {
                    IconButton { size: Size::Xs, label: t!("Edit"), on_click: move |_| draft.set(Some(content.clone())), Pencil { size: 12 } }
                }
            }
            if let Some(message) = error() {
                div { class: "ss-review-notice", InlineError { message, on_dismiss: move |()| error.set(None) } }
            }
            if let Some(message) = file.error() {
                div { class: "ss-review-notice", InlineError { message } }
            } else if data.is_none() {
                div { class: "empty ss-placeholder-reveal", Spinner {} }
            } else if data.as_ref().is_some_and(|file| file.is_binary) {
                Empty { title: t!("This is a binary file.") }
            } else if let Some(value) = draft() {
                FileEditor {
                    value, on_change: move |text| draft.set(Some(text)),
                    on_key_down: move |event: KeyboardEvent| {
                        if event.key() == Key::Character("s".to_owned()) && event.modifiers().meta() {
                            event.prevent_default();
                            save_pressed(false);
                        }
                        if event.key() == Key::Escape {
                            event.halt();
                            draft.set(None);
                        }
                    },
                }
            } else {
                for nonce in [nonce] {
                    VirtualList::<String> {
                        key: "{nonce}", class: "code-surface ss-review-lines selectable", items: lines(), overscan: 30,
                        item_key: |line: VirtualItem<String>| line.index.to_string(), estimate_size: |_| 20.0,
                        scroll_to_index: line.map(|line| line - 1),
                        render: {
                            let language = language.clone();
                            move |line: VirtualItem<String>| {
                                let number = line.index as i64 + 1;
                                rsx! {
                                    div { class: "ss-diff-line ss-review-line", "data-kind": "context", "data-focus": focused(number).then_some("true"),
                                        span { class: "ss-diff-num", "{number}" }
                                        span { class: "ss-diff-text",
                                            if line.value().is_empty() { " " } else { {highlighted(&line.value(), Some(&language))} }
                                        }
                                    }
                                }
                            }
                        },
                    }
                }
                if truncated {
                    div { class: "caption ss-review-note", {t!("The file is large, so only the beginning is shown. You can't edit this file here.")} }
                }
            }
            ConfirmDialog {
                open: conflict(), title: t!("The file changed"), confirm_label: t!("Overwrite"), danger: true,
                message: rsx! { {t!("The file on disk changed after you started editing. Overwriting with your edits discards those changes.")} },
                on_confirm: move |()| {
                    conflict.set(false);
                    save_forced(true);
                },
                on_close: move |()| {
                    conflict.set(false);
                    draft.set(None);
                    file.refetch();
                },
            }
        }
    }
}

#[component]
fn FileEditor(value: String, on_change: EventHandler<String>, on_key_down: EventHandler<KeyboardEvent>) -> Element {
    let editor = use_element();
    use_undo_steps(editor, &value);
    use_mount(move || focus_at_start(editor));
    rsx! {
        textarea {
            onmounted: editor.mount(), class: "code-surface ss-file-editor", value, spellcheck: "false",
            oninput: move |event| on_change.call(event.value()), onkeydown: move |event| on_key_down.call(event),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(path: &str, children: Option<Vec<FileTreeNode>>) -> FileTreeNode {
        let kind = if children.is_some() { FileTreeKind::Directory } else { FileTreeKind::File };
        FileTreeNode { name: file_name(path), path: path.to_owned(), kind, children }
    }

    #[test]
    fn 펼친_폴더만_줄로_놓고_거르면_파일만_남는다() {
        let nodes = [node("src", Some(vec![node("src/a", Some(vec![node("src/a/Main.rs", None)])), node("src/b.rs", None)])), node("README.md", None)];
        let paths = |rows: &[TreeRow]| rows.iter().map(|row| (row.path.clone(), row.depth)).collect::<Vec<_>>();
        let mut rows = Vec::new();
        open_rows(&nodes, &HashSet::from(["src".to_owned()]), 0, &mut rows);
        assert_eq!(paths(&rows), [("src", 0), ("src/a", 1), ("src/b.rs", 1), ("README.md", 0)].map(|(path, depth)| (path.to_owned(), depth)));
        rows.clear();
        matching_rows(&nodes, "main", &mut rows);
        assert_eq!(paths(&rows), [("src/a/Main.rs".to_owned(), 0)]);
    }
}
