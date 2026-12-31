use std::collections::{HashMap, HashSet};

use shared_content::wiki::WikiFileKind;
use shared_protocol::{Intent, WikiSearchHitValue, WikiStateValue, WikiTreeNode, intents};
use ui_base::prelude::*;
use ui_kit::icons::{FileCode, FileText, Folder, FolderOpen, FolderX, ImageIcon, RefreshCw, Search, Waypoints};
use ui_kit::ui::{
    ControlSize, EmptyState, Item, ItemAlign, ItemDensity, ListFocusOptions, ListOrientation, Skeleton, StatusVariant, Text, TextColor, TextInput, TextType,
    TreeList, TreeListItemData, use_animated_layout, use_list_focus,
};
use ui_kit::{IconButton, ListColumn, MarkedPart, MarkedText, PageHeader};
use wasm_bindgen::prelude::*;
use web_sys::{HtmlElement, MutationObserver, MutationObserverInit, MutationRecord, ScrollBehavior, ScrollIntoViewOptions, ScrollLogicalPosition};

const FOLDER: &str = "dir:";
const REVEAL_DELAY_MS: u32 = 220;
const SEARCH_MIN_LENGTH: usize = 2;
const TREE_ROW: &str = "[role=\"treeitem\"]";
const SKELETON_ROWS: [(i64, i64); 9] = [(0, 40), (1, 64), (2, 78), (2, 56), (2, 70), (1, 48), (1, 58), (1, 44), (0, 36)];

#[derive(Default)]
struct Expansion {
    generations: HashMap<String, i64>,
    touched: HashSet<String>,
    reported: HashSet<String>,
    paths: HashMap<String, String>,
    known: HashSet<String>,
}

impl Expansion {
    fn settle(&mut self, expanded: &HashSet<String>) {
        if self.known == *expanded {
            return;
        }
        for path in expanded.difference(&self.known) {
            if !self.reported.remove(path) && self.touched.remove(path) {
                *self.generations.entry(path.clone()).or_default() += 1;
            }
        }
        self.known.clone_from(expanded);
    }

    fn folder_id(&mut self, path: &str) -> String {
        let id = match self.generations.get(path) {
            None => format!("{FOLDER}{path}"),
            Some(count) => format!("{FOLDER}{path}\u{1f}{count}"),
        };
        if !self.paths.contains_key(&id) {
            self.paths.insert(id.clone(), path.to_owned());
        }
        id
    }

    fn heard(&mut self, id: &str, open: bool) -> Option<String> {
        let path = self.paths.get(id)?.clone();
        if self.known.contains(&path) == open {
            return None;
        }
        self.touched.insert(path.clone());
        if open {
            self.reported.insert(path.clone());
        }
        Some(path)
    }
}

#[component]
pub fn WikiSidebar(
    state: ReadSignal<Option<WikiStateValue>>,
    current: Option<String>,
    expanded: ReadSignal<HashSet<String>>,
    on_folder: EventHandler<(String, bool)>,
    on_open: EventHandler<String>,
    on_graph: EventHandler<()>,
    on_refresh: EventHandler<()>,
) -> Element {
    let mut search_text = use_signal(String::new);
    let searching = jskit::text::trim(&search_text.read()).chars().count() >= SEARCH_MIN_LENGTH;
    let (revision, refreshing, available, tree_ready) = {
        let state = state.read();
        let state = state.as_ref();
        (
            state.map_or(0, |state| state.revision),
            state.is_some_and(|state| state.refreshing),
            state.is_none_or(|state| state.available),
            state.is_some_and(|state| state.tree.is_some()),
        )
    };
    let options = LiveSearchOptions { min_length: SEARCH_MIN_LENGTH, ..LiveSearchOptions::default() };
    let hits = use_live_search::<Vec<WikiSearchHitValue>>(intents::WikiSearch::NAME, &search_text.read(), json!({}), options, revision);

    let scroll = use_element();
    let tree = use_element();
    let search_box = use_element();
    let expansion = use_hook(|| CopyValue::new(Expansion::default()));

    let reveal_timer = use_timer();
    use_layout((current.clone(), tree_ready, searching), {
        let current = current.clone();
        move || {
            let current = current.filter(|_| tree_ready && !searching)?;
            reveal_timer.set(REVEAL_DELAY_MS, move || reveal_row(scroll, &current));
            Some(move || reveal_timer.clear())
        }
    });

    let results = use_list_focus(ListFocusOptions {
        item_selector: "[role=\"option\"]".to_owned(),
        orientation: ListOrientation::Vertical,
        has_home_end: true,
        has_roving_tab_index: true,
    });
    let back_to_search = move |event: &KeyboardEvent, at_top: bool| {
        if event.key() != Key::ArrowUp || !at_top {
            return false;
        }
        let Some(input) = search_box.get().and_then(|field| field.query_html("input")) else { return false };
        event.prevent_default();
        let _ = input.focus();
        true
    };
    let on_result_key = move |event: KeyboardEvent| {
        let option = event.native_target().and_then(|target| target.closest_html("[role=\"option\"][data-page-id]"));
        if event.key() == Key::Enter
            && let Some(page_id) = option.as_ref().and_then(|option| option.get_attribute("data-page-id"))
        {
            event.prevent_default();
            on_open.call(page_id);
            return;
        }
        let at_top = option.is_some() && results.get_items().first() == option.as_ref();
        if !back_to_search(&event, at_top) {
            results.handle_key_down(event);
        }
    };
    let on_tree_key = use_callback(move |event: KeyboardEvent| {
        let row = event.native_target().and_then(|target| target.closest_html(TREE_ROW));
        let at_top = row.is_some() && row == tree.get().and_then(|tree| tree.query_html(TREE_ROW));
        back_to_search(&event, at_top);
    });
    let on_search_key = move |event: KeyboardEvent| {
        if event.is_composing() {
            return;
        }
        match event.key() {
            Key::ArrowDown => {
                let moved = if searching { results.focus_first() } else { focus_tree(tree) };
                if moved {
                    event.prevent_default();
                }
            }
            Key::Escape if !search_text.peek().is_empty() => {
                event.prevent_default();
                search_text.set(String::new());
            }
            _ => {}
        }
    };

    let body = if searching {
        match hits.data {
            None => rsx! {},
            Some(found) if found.is_empty() && hits.pending => rsx! {},
            Some(found) if found.is_empty() => rsx! {
                EmptyState {
                    is_compact: true,
                    title: rsx! { {t!("No documents found.")} },
                    description: rsx! { {t!("Try other words. The search also finds documents with a similar meaning.")} },
                }
            },
            Some(found) => {
                let caption = t!("{hitCount, plural, one {# document} other {# documents}} found", hitCount = found.len());
                rsx! {
                    div {
                        onmounted: results.list_ref.mount(),
                        class: "wiki-hits",
                        role: "listbox",
                        "aria-label": caption.clone(),
                        onkeydown: on_result_key,
                        onfocusin: move |event| results.handle_focus(event),
                        Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, class: "wiki-nav-caption", "{caption}" }
                        for hit in found {
                            SearchHit { key: "{hit.id}", selected: current.as_ref() == Some(&hit.id), hit, on_open }
                        }
                    }
                }
            }
        }
    } else if tree_ready {
        rsx! { DocumentTree { state, current, expanded, scroll, tree, expansion, on_folder, on_open, on_key_down: on_tree_key } }
    } else if !available {
        rsx! {
            EmptyState {
                class: "wiki-empty",
                icon: rsx! { FolderX { size: 24.0 } },
                title: rsx! { {t!("Can't find the llm-wiki vault.")} },
                description: rsx! { {t!("Check the soguem repo path in Settings and the llm-wiki symbolic link.")} },
            }
        }
    } else {
        rsx! { TreeSkeleton {} }
    };

    rsx! {
        ListColumn { label: t!("Wiki documents"),
            PageHeader { title: rsx! { {t!("Wiki")} }, divider: false,
                IconButton { label: t!("Show the document link graph."), on_click: move |_| on_graph.call(()), Waypoints { size: 16.0 } }
                IconButton { label: t!("Reload the document list."), pending: refreshing, on_click: move |_| on_refresh.call(()), RefreshCw { size: 16.0 } }
            }
            div { class: "wiki-search", onmounted: search_box.mount(),
                TextInput {
                    label: t!("Search wiki documents"),
                    is_label_hidden: true,
                    placeholder: t!("Search by meaning (2+ characters)"),
                    value: search_text(),
                    on_change: move |text| search_text.set(text),
                    on_key_down: on_search_key,
                    size: ControlSize::Md,
                    width: "100%",
                    start_icon: rsx! { Search { size: 14.0 } },
                    has_clear: true,
                    is_loading: hits.pending,
                    status_variant: StatusVariant::Detached,
                }
            }
            div { class: "wiki-nav", onmounted: scroll.mount(), {body} }
        }
    }
}

fn reveal_row(scroll: ElementRef, page_id: &str) {
    let Some(container) = scroll.get() else { return };
    let rows = container.query_all_html("[data-tree-id]");
    let Some(row) = rows.iter().find(|row| row.get_attribute("data-tree-id").as_deref() == Some(page_id)) else { return };
    let (area, rect) = (container.rect(), row.rect());
    if rect.top >= area.top && rect.bottom <= area.bottom {
        return;
    }
    let options = ScrollIntoViewOptions::new();
    options.set_block(ScrollLogicalPosition::Center);
    options.set_behavior(ScrollBehavior::Smooth);
    row.scroll_into_view_with_scroll_into_view_options(&options);
}

fn focus_tree(tree: ElementRef) -> bool {
    let Some(tree) = tree.get() else { return false };
    let selectors = ["[role=\"treeitem\"][aria-selected=\"true\"]", "[role=\"treeitem\"][tabindex=\"0\"]", TREE_ROW];
    let Some(row) = selectors.iter().find_map(|selector| tree.query_html(selector)) else { return false };
    let _ = row.focus();
    true
}

#[component]
fn SearchHit(hit: WikiSearchHitValue, selected: bool, on_open: EventHandler<String>) -> Element {
    let WikiSearchHitValue { id, title, snippet } = hit;
    let parts: Vec<MarkedPart> = snippet.into_iter().map(|part| MarkedPart { text: part.text, mark: part.mark == Some(true) }).collect();
    let page_id = id.clone();
    rsx! {
        Item {
            density: ItemDensity::Compact,
            class: "wiki-hit",
            role: "option",
            tabindex: -1,
            "data-page-id": id.clone(),
            "aria-selected": "{selected}",
            is_selected: selected,
            on_click: move |_| on_open.call(page_id.clone()),
            align: ItemAlign::FirstLine,
            start_content: rsx! { FileText { size: 16.0, class: "wiki-tree-icon" } },
            label: rsx! { "{title}" },
            label_lines: 1,
            description: rsx! {
                span { class: "wiki-hit-body",
                    span { class: "wiki-hit-snippet", MarkedText { parts } }
                    span { class: "wiki-hit-path", "{id}" }
                }
            },
        }
    }
}

struct TreeBuilder<'a> {
    expanded: &'a HashSet<String>,
    current: Option<&'a str>,
    expansion: &'a mut Expansion,
    presses: &'a mut HashMap<String, EventHandler<MouseEvent>>,
    on_open: EventHandler<String>,
}

impl TreeBuilder<'_> {
    fn items(&mut self, node: &WikiTreeNode) -> Vec<TreeListItemData> {
        let mut items = Vec::with_capacity(node.folders.len() + node.pages.len() + node.files.len());
        for folder in &node.folders {
            let is_expanded = self.expanded.contains(&folder.rel_path);
            let icon = if is_expanded {
                rsx! { FolderOpen { size: 16.0, class: "wiki-tree-icon" } }
            } else {
                rsx! { Folder { size: 16.0, class: "wiki-tree-icon" } }
            };
            items.push(TreeListItemData {
                start_content: Some(icon),
                is_expanded,
                children: self.items(folder),
                ..TreeListItemData::new(self.expansion.folder_id(&folder.rel_path), row_label(&folder.name))
            });
        }
        for page in &node.pages {
            items.push(self.document(&page.id, &page.title, rsx! { FileText { size: 16.0, class: "wiki-tree-icon" } }));
        }
        for file in &node.files {
            let icon = match file.kind {
                WikiFileKind::Image => rsx! { ImageIcon { size: 16.0, class: "wiki-tree-icon" } },
                WikiFileKind::Text => rsx! { FileCode { size: 16.0, class: "wiki-tree-icon" } },
            };
            items.push(self.document(&file.id, &file.title, icon));
        }
        items
    }

    fn document(&mut self, id: &str, title: &str, icon: Element) -> TreeListItemData {
        let on_open = self.on_open;
        let press = *self.presses.entry(id.to_owned()).or_insert_with_key(|id| {
            let id = id.clone();
            EventHandler::new(move |_| on_open.call(id.clone()))
        });
        TreeListItemData {
            start_content: Some(icon),
            is_selected: self.current == Some(id),
            on_click: Some(press),
            ..TreeListItemData::new(id, row_label(title))
        }
    }
}

fn row_label(text: &str) -> Element {
    rsx! { Text { max_lines: 1, "{text}" } }
}

#[component]
fn DocumentTree(
    state: ReadSignal<Option<WikiStateValue>>,
    current: Option<String>,
    expanded: ReadSignal<HashSet<String>>,
    scroll: ElementRef,
    tree: ElementRef,
    expansion: CopyValue<Expansion>,
    on_folder: EventHandler<(String, bool)>,
    on_open: EventHandler<String>,
    on_key_down: EventHandler<KeyboardEvent>,
) -> Element {
    let mut expansion = expansion;
    let mut presses = use_hook(|| CopyValue::new(HashMap::new()));
    let animated_layout = use_animated_layout(scroll);

    use_mount(move || {
        let root = tree.get()?;
        let scope = ScopeHandle::current();
        let heard = Closure::<dyn FnMut(Vec<MutationRecord>)>::new(move |records: Vec<MutationRecord>| {
            scope.run(|| {
                for record in records {
                    let Some(row) = record.target().and_then(|target| target.dyn_into::<HtmlElement>().ok()) else { continue };
                    if row.get_attribute("role").as_deref() != Some("treeitem") {
                        continue;
                    }
                    let open = row.get_attribute("aria-expanded").as_deref() == Some("true");
                    let path = row.get_attribute("data-tree-id").and_then(|id| expansion.write().heard(&id, open));
                    if let Some(path) = path {
                        on_folder.call((path, open));
                    }
                }
            });
        });
        let observer = MutationObserver::new(heard.as_ref().unchecked_ref()).ok()?;
        let options = MutationObserverInit::new();
        options.set_subtree(true);
        options.set_attributes(true);
        options.set_attribute_filter(&js_sys::Array::of1(&"aria-expanded".into()));
        let _ = observer.observe_with_options(&root, &options);
        Some(move || {
            observer.disconnect();
            drop(heard);
        })
    });

    let items = {
        let (state, expanded) = (state.read(), expanded.read());
        let mut expansion = expansion.write();
        expansion.settle(&expanded);
        let mut builder = TreeBuilder { expanded: &expanded, current: current.as_deref(), expansion: &mut expansion, presses: &mut presses.write(), on_open };
        state.as_ref().and_then(|state| state.tree.as_ref()).map(|root| builder.items(root)).unwrap_or_default()
    };
    rsx! {
        TreeList {
            reference: tree,
            items,
            density: ItemDensity::Compact,
            "aria-label": t!("Documents"),
            animated_layout,
            class: "wiki-tree",
            on_key_down,
        }
    }
}

#[component]
fn TreeSkeleton() -> Element {
    rsx! {
        div { class: "wiki-tree-skeleton", role: "status", "aria-label": t!("Loading the document list…"),
            for (index , (depth , width)) in SKELETON_ROWS.into_iter().enumerate() {
                div { key: "{index}", class: "wiki-tree-skeleton-row", style: "padding-inline-start: calc(var(--spacing-3) + {depth} * var(--spacing-4))",
                    Skeleton { width: 16, height: 16, radius: 1, index: index as i64 }
                    Skeleton { width: "{width}%", height: 12, index: index as i64 }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(paths: &[&str]) -> HashSet<String> {
        paths.iter().map(|path| (*path).to_owned()).collect()
    }

    #[test]
    fn 밖에서_펼친_폴더는_사람이_만진_적이_있을_때만_새_이름을_얻는다() {
        let mut expansion = Expansion::default();
        expansion.settle(&set(&["wiki"]));
        assert_eq!(expansion.folder_id("wiki"), "dir:wiki");

        expansion.settle(&set(&["wiki", "wiki/concepts"]));
        assert_eq!(expansion.folder_id("wiki/concepts"), "dir:wiki/concepts");

        assert_eq!(expansion.heard("dir:wiki/concepts", false).as_deref(), Some("wiki/concepts"));
        expansion.settle(&set(&["wiki"]));
        assert_eq!(expansion.folder_id("wiki/concepts"), "dir:wiki/concepts");

        expansion.settle(&set(&["wiki", "wiki/concepts"]));
        assert_eq!(expansion.folder_id("wiki/concepts"), "dir:wiki/concepts\u{1f}1");
        assert_eq!(expansion.heard("dir:wiki/concepts\u{1f}1", false).as_deref(), Some("wiki/concepts"));
    }

    #[test]
    fn 사람이_펼친_폴더는_이름이_그대로다() {
        let mut expansion = Expansion::default();
        expansion.settle(&set(&["wiki"]));
        let id = expansion.folder_id("wiki/sources");
        assert_eq!(expansion.heard(&id, true).as_deref(), Some("wiki/sources"));
        expansion.settle(&set(&["wiki", "wiki/sources"]));
        assert_eq!(expansion.folder_id("wiki/sources"), id);
    }

    #[test]
    fn 이미_아는_상태와_모르는_줄은_알리지_않는다() {
        let mut expansion = Expansion::default();
        expansion.settle(&set(&["wiki"]));
        let id = expansion.folder_id("wiki");
        assert_eq!(expansion.heard(&id, true), None);
        assert_eq!(expansion.heard("wiki/index.md", true), None);
    }
}
