use std::rc::Rc;

use jskit::text;
use shared_protocol::{KnowledgeHitValue, KnowledgeSearchValue, KnowledgeSourceName, KnowledgeStateValue, KnowledgeTextPart};
use ui_base::icons::{Clock, FileText, Layers};
use ui_base::prelude::*;
use ui_base::{LiveSearchOptions, NativeEvent, NavOptions, is_section_id, navigate, read_stored_strings, section_info, use_live_search, write_stored};
use ui_kit::ui::{
    CommandPaletteEmpty, CommandPaletteFooter, CommandPaletteGroup, CommandPaletteInput, CommandPaletteItem, CommandPaletteList, ControlSize, Dialog,
    DialogPosition, DialogPurpose, Kbd, Layout, LayoutContent, LayoutFooter, LayoutHeader, Length, SegmentedControl, SegmentedControlItem, Text, TextColor,
    TextType, TextWeight, WordBreak,
};
use ui_kit::{Button, ButtonVariant, MarkedPart, MarkedText, Size, Spinner, use_swap};

const LIMIT: i64 = 24;
const RECENT_KEY: &str = "soguem.knowledgeRecent";
const RECENT_LIMIT: usize = 6;

type Filter = Option<KnowledgeSourceName>;

fn filter_name(filter: Filter) -> &'static str {
    filter.map_or("all", |source| source.as_str())
}

#[derive(Clone, PartialEq)]
enum Item {
    Hit { hit: Box<KnowledgeHitValue>, group: i64 },
    Recent(String),
}

impl Item {
    fn key(&self) -> String {
        match self {
            Item::Hit { hit, .. } => hit.id.clone(),
            Item::Recent(query) => format!("recent:{query}"),
        }
    }

    fn group(&self) -> i64 {
        match self {
            Item::Hit { group, .. } => *group,
            Item::Recent(_) => -1,
        }
    }
}

fn hit_items(value: &KnowledgeSearchValue) -> Vec<Item> {
    let top = value.top.iter().map(|hit| Item::Hit { hit: Box::new(hit.clone()), group: -1 });
    let rest = value.groups.iter().zip(0..).flat_map(|(group, at)| group.hits.iter().map(move |hit| Item::Hit { hit: Box::new(hit.clone()), group: at }));
    top.chain(rest).collect()
}

fn moved(items: &[Item], to: i64) -> Option<&Item> {
    let last = i64::try_from(items.len()).unwrap_or(i64::MAX) - 1;
    items.get(usize::try_from(last.min(to.max(0))).ok()?)
}

fn jumped(items: &[Item], here: i64, down: bool) -> Option<&Item> {
    if !down && here <= 0 {
        return items.first();
    }
    items.iter().find(|item| matches!(item, Item::Hit { .. }) && if down { item.group() > here } else { item.group() == here - 1 })
}

fn section_icon(section: Option<&str>) -> LucideIcon {
    section.and_then(section_info).map_or(FileText, |info| info.icon)
}

fn load_recent() -> Vec<String> {
    let mut recent = read_stored_strings(RECENT_KEY);
    recent.truncate(RECENT_LIMIT);
    recent
}

fn marked(parts: &[KnowledgeTextPart]) -> Vec<MarkedPart> {
    parts.iter().map(|part| MarkedPart { text: part.text.clone(), mark: part.mark == Some(true) }).collect()
}

#[derive(Clone, PartialEq)]
struct FilterEntry {
    value: Filter,
    label: String,
    section: Option<String>,
}

#[component]
pub fn KnowledgePalette(open: bool, on_close: EventHandler<()>, state: Option<KnowledgeStateValue>) -> Element {
    let mut draft = use_signal(String::new);
    let mut filter = use_signal(|| None as Filter);
    let mut chosen = use_signal(|| None::<String>);
    let mut recent = use_signal(load_recent);
    let input = use_element();

    use_layout(open, move || {
        if !open {
            draft.set(String::new());
            chosen.set(None);
        }
    });

    let args = match filter() {
        None => json!({ "k": LIMIT }),
        Some(source) => json!({ "k": LIMIT, "sources": [source.as_str()] }),
    };
    let search =
        use_live_search::<KnowledgeSearchValue>("knowledge.search", &draft.read(), args, LiveSearchOptions { enabled: open, ..Default::default() }, filter());
    let value = search.data.clone();
    let typing = !text::trim(&draft.read()).is_empty();

    let items: Rc<Vec<Item>> =
        Rc::new(if typing { value.as_ref().map(hit_items).unwrap_or_default() } else { recent.read().iter().cloned().map(Item::Recent).collect() });
    let index = chosen.read().as_ref().and_then(|key| items.iter().position(|item| item.key() == *key)).unwrap_or(0);
    let selected = items.get(index).cloned();
    let selected_key = selected.as_ref().map(Item::key);
    let previewed = selected.clone().and_then(|item| match &item {
        Item::Hit { hit, .. } => Some((**hit).clone()).map(|hit| (item, hit)),
        Item::Recent(_) => None,
    });

    use_layout((draft(), filter()), move || chosen.set(None));

    let pick = use_callback(move |(item, beside): (Item, bool)| {
        let hit = match item {
            Item::Recent(query) => {
                draft.set(query);
                input.focus();
                return;
            }
            Item::Hit { hit, .. } => hit,
        };
        let Some(target) = hit.target.filter(|target| is_section_id(&target.section)) else { return };
        let asked = text::trim(&draft.peek()).to_owned();
        let mut next = vec![asked.clone()];
        next.extend(recent.peek().iter().filter(|entry| **entry != asked).cloned());
        next.truncate(RECENT_LIMIT);
        write_stored(RECENT_KEY, &next);
        recent.set(next);
        navigate(&target.section, target.args, NavOptions { beside });
        on_close.call(());
    });
    let choose = use_callback(move |key: String| {
        if chosen.peek().as_ref() != Some(&key) {
            chosen.set(Some(key));
        }
    });

    let status = state.and_then(|state| state.status);
    let sources = status.as_ref().map(|status| status.sources.clone()).unwrap_or_default();
    let mut filters = vec![FilterEntry { value: None, label: t!("All"), section: None }];
    filters.extend(sources.iter().map(|source| FilterEntry { value: Some(source.name), label: source.label.clone(), section: source.section.clone() }));

    let choices: Vec<Filter> = filters.iter().map(|entry| entry.value).collect();
    let (rows, current_item) = (items.clone(), selected.clone());
    let on_key_down = move |event: KeyboardEvent| {
        if event.is_composing() {
            return;
        }
        let meta = event.modifiers().meta();
        let digit = event.code().to_string().strip_prefix("Digit").and_then(|digit| digit.parse::<usize>().ok()).filter(|digit| (1..=9).contains(digit));
        if let Some(digit) = digit.filter(|_| meta) {
            if let Some(next) = choices.get(digit - 1) {
                event.prevent_default();
                filter.set(*next);
            }
            return;
        }
        let at = i64::try_from(index).unwrap_or(i64::MAX);
        let here = current_item.as_ref().map_or(-1, Item::group);
        let next = match event.key() {
            Key::ArrowDown if meta => jumped(&rows, here, true),
            Key::ArrowDown => moved(&rows, at + 1),
            Key::ArrowUp if meta => jumped(&rows, here, false),
            Key::ArrowUp => moved(&rows, at - 1),
            Key::Enter => {
                event.prevent_default();
                if let Some(item) = current_item.clone() {
                    pick.call((item, meta));
                }
                return;
            }
            Key::Escape => {
                if !draft.peek().is_empty() {
                    event.prevent_default();
                    event.halt();
                    draft.set(String::new());
                }
                return;
            }
            _ => return,
        };
        event.prevent_default();
        if let Some(next) = next {
            chosen.set(Some(next.key()));
        }
    };

    let pending = search.pending;
    let failed = search.error.is_some();
    let lexical = status.as_ref().is_some_and(|status| !status.embedding || status.embedded_chunks == 0);
    let shown = value.as_ref().filter(|_| typing);
    let footnote = search
        .error
        .clone()
        .or_else(|| shown.and_then(|value| value.note.clone()))
        .or_else(|| status.as_ref().and_then(|status| status.indexing.paused.clone()))
        .or_else(|| {
            lexical.then(|| {
                t!("Searching by words only, because there is no embedding model or vectors are still being filled. Install the model under Setup status in Settings.")
            })
        });
    let hint = footnote.or_else(|| shown.map(|value| value.mode_label.clone())).unwrap_or_default();
    let source_names: Vec<String> = sources.iter().filter(|source| source.on_request != Some(true)).map(|source| source.label.clone()).collect();
    let placeholder = match filter() {
        None if source_names.is_empty() => t!("Search wiki, meetings and boards"),
        None => t!("Search {sourceNames}", sourceNames = source_names.join(&tc!("list", ", "))),
        Some(source) => {
            let label = filters.iter().find(|entry| entry.value == Some(source)).map(|entry| entry.label.clone()).unwrap_or_default();
            t!("Search {label}", label = label)
        }
    };

    let end_content = rsx! {
        span { class: "sp-spinner",
            if pending {
                Spinner { size: 12.0 }
            }
        }
        if filters.len() > 2 {
            SegmentedControl {
                label: t!("Category"),
                size: ControlSize::Sm,
                value: filter_name(filter()),
                panel_id: "sp-list",
                on_change: move |next: String| {
                    filter.set(KnowledgeSourceName::parse(&next));
                    input.focus();
                },
                for (at , entry) in filters.iter().cloned().enumerate() {
                    FilterChoice { key: "{filter_name(entry.value)}", at: at + 1, entry }
                }
            }
        }
    };
    let header = rsx! {
        LayoutHeader { has_divider: true, padding: 0,
            CommandPaletteInput {
                reference: input,
                value: draft(),
                on_value_change: move |next| draft.set(next),
                on_key_down,
                label: t!("Knowledge search"),
                "data-autofocus": "",
                placeholder,
                role: "combobox",
                "aria-expanded": typing.to_string(),
                "aria-controls": "sp-list",
                "aria-autocomplete": "list",
                end_content,
            }
        }
    };
    let row = |hit: KnowledgeHitValue| {
        let is_selected = matches!(&selected, Some(Item::Hit { hit: picked, .. }) if picked.id == hit.id);
        let item = items.iter().find(|item| matches!(item, Item::Hit { hit: known, .. } if known.id == hit.id)).cloned();
        rsx! {
            HitRow {
                key: "{hit.id}",
                hit,
                is_selected,
                on_choose: choose,
                on_pick: move |()| {
                    if let Some(item) = item.clone() {
                        pick.call((item, false));
                    }
                },
            }
        }
    };
    let results = rsx! {
        div { class: "sp-body",
            CommandPaletteList { id: "sp-list", label: t!("Search results"), class: "sp-list",
                if let Some(top) = value.as_ref().and_then(|value| value.top.clone()) {
                    CommandPaletteGroup { heading: t!("Best match"),
                        for hit in [top] {
                            {row(hit)}
                        }
                    }
                }
                for group in value.iter().flat_map(|value| value.groups.clone()) {
                    CommandPaletteGroup { key: "{group.source.as_str()}", heading: group.label.clone(), class: "sp-group",
                        if filter().is_none() {
                            Button {
                                variant: ButtonVariant::Link,
                                size: Size::Sm,
                                class: "sp-more",
                                tabindex: -1,
                                on_mouse_down: move |event: MouseEvent| event.prevent_default(),
                                on_click: move |_| filter.set(Some(group.source)),
                                {t!("Show only {label}", label = group.label)}
                            }
                        }
                        for hit in group.hits.clone() {
                            {row(hit)}
                        }
                    }
                }
                if value.is_none() && pending {
                    CommandPaletteEmpty { Spinner { size: 18.0 } }
                }
                if value.is_some() && items.is_empty() && !pending {
                    CommandPaletteEmpty { {t!("No documents match “{query}”.", query = search.query)} }
                }
            }
            div { class: "sp-preview",
                if let Some((item, hit)) = previewed {
                    Preview { hit, on_open: move |beside| pick.call((item.clone(), beside)) }
                }
            }
        }
    };
    let beginning = rsx! {
        div { class: "sp-start",
            if !recent.read().is_empty() {
                CommandPaletteList { label: t!("Recent searches"), class: "sp-recent",
                    CommandPaletteGroup { heading: t!("Recent searches"),
                        for item in items.iter().cloned() {
                            if let Item::Recent(query) = item.clone() {
                                CommandPaletteItem {
                                    key: "{item.key()}",
                                    value: item.key(),
                                    is_selected: selected_key == Some(item.key()),
                                    on_mouse_move: {
                                        let key = item.key();
                                        move |_| choose.call(key.clone())
                                    },
                                    on_select: move |_| pick.call((item.clone(), false)),
                                    Clock { size: 16, class: "sp-row-icon" }
                                    Text { r#type: TextType::Label, max_lines: 1, "{query}" }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "sp-sources",
                for source in sources {
                    SourceCount { key: "{source.name.as_str()}", section: source.section, label: source.label, documents: source.documents }
                }
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, {t!("Finds by meaning, even when the words differ.")} }
            }
        }
    };
    let footer = rsx! {
        LayoutFooter { has_divider: true, padding: 0,
            CommandPaletteFooter { class: "sp-foot",
                span { class: "sp-foot-note truncate", "data-error": failed.then_some(""), title: "{hint}", "{hint}" }
                Hint { keys: vec!["↑", "↓"], {t!("Move")} }
                Hint { keys: vec!["↩"], {t!("Open")} }
                Hint { keys: vec!["⌘+↩"], {t!("Open beside")} }
                Hint { keys: vec!["esc"],
                    if typing {
                        {t!("Clear")}
                    } else {
                        {t!("Close")}
                    }
                }
            }
        }
    };
    rsx! {
        Dialog {
            is_open: open,
            on_open_change: move |next: bool| {
                if !next {
                    on_close.call(());
                }
            },
            purpose: DialogPurpose::Info,
            width: 760,
            padding: 0,
            position: DialogPosition { top: Some(Length::Css("max(48px, 14vh)".to_owned())), ..Default::default() },
            aria_label: t!("Knowledge search"),
            class: "sp-dialog",
            Layout {
                header,
                content: rsx! {
                    LayoutContent { padding: 0, is_scrollable: false,
                        if typing {
                            {results}
                        } else {
                            {beginning}
                        }
                    }
                },
                footer,
            }
        }
    }
}

#[component]
fn FilterChoice(at: usize, entry: FilterEntry) -> Element {
    let Icon = if entry.value.is_none() { Layers } else { section_icon(entry.section.as_deref()) };
    let label = match entry.value {
        None => t!("{label} (⌘{at})", label = entry.label, at = at),
        Some(_) => t!("{label} only (⌘{at})", label = entry.label, at = at),
    };
    rsx! {
        SegmentedControlItem { value: filter_name(entry.value), label, is_label_hidden: true, icon: rsx! { Icon { size: 16 } } }
    }
}

#[component]
fn SourceCount(section: Option<String>, label: String, documents: i64) -> Element {
    let Icon = section_icon(section.as_deref());
    rsx! {
        span { class: "sp-source",
            Icon { size: 12 }
            Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, "{label}" " " "{documents}" }
        }
    }
}

#[component]
fn HitRow(hit: KnowledgeHitValue, is_selected: bool, on_choose: EventHandler<String>, on_pick: EventHandler<()>) -> Element {
    let Icon = section_icon(hit.target.as_ref().map(|target| target.section.as_str()));
    let id = hit.id.clone();
    rsx! {
        CommandPaletteItem {
            value: hit.id,
            is_selected,
            class: "sp-row",
            on_mouse_move: move |_| on_choose.call(id.clone()),
            on_select: move |_| on_pick.call(()),
            Icon { size: 16, class: "sp-row-icon" }
            span { class: "sp-row-main",
                Text { r#type: TextType::Label, max_lines: 1,
                    "{hit.title}"
                    if let Some(heading) = hit.heading {
                        Text { r#type: TextType::Label, color: TextColor::Secondary, " · " "{heading}" }
                    }
                }
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, max_lines: 1,
                    if let Some(meta) = hit.meta {
                        "{meta}"
                        " · "
                    }
                    MarkedText { parts: marked(&hit.snippet) }
                }
            }
        }
    }
}

#[component]
fn Preview(hit: KnowledgeHitValue, on_open: EventHandler<bool>) -> Element {
    let section = hit.target.as_ref().and_then(|target| section_info(&target.section)).map(|info| info.title);
    let swap = use_swap(hit.id.clone());
    let origin = std::iter::once(hit.source_label.clone()).chain(hit.meta.clone()).collect::<Vec<_>>().join(" · ");
    let excerpt = marked(&hit.excerpt);
    rsx! {
        div { class: classes!("sp-preview-body", swap),
            div { class: "sp-preview-head",
                Text { r#as: "div", r#type: TextType::Large, weight: TextWeight::Semibold, word_break: WordBreak::BreakWord, "{hit.title}" }
                Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, max_lines: 1, "{origin}" }
            }
            if let Some(description) = hit.description {
                Text { r#as: "div", r#type: TextType::Body, color: TextColor::Secondary, "{description}" }
            }
            if let Some(heading) = hit.heading {
                Text { r#as: "div", r#type: TextType::Label, weight: TextWeight::Semibold, word_break: WordBreak::BreakWord, "{heading}" }
            }
            div { class: "sp-preview-text selectable", MarkedText { parts: excerpt } }
            if hit.target.is_some() {
                div { class: "sp-preview-actions",
                    Button {
                        size: Size::Sm,
                        on_mouse_down: move |event: MouseEvent| event.prevent_default(),
                        on_click: move |_| on_open.call(false),
                        if let Some(place) = section {
                            {t!("Open in {where}", where = place)}
                        } else {
                            {t!("Open")}
                        }
                    }
                    Button {
                        size: Size::Sm,
                        variant: ButtonVariant::Ghost,
                        on_mouse_down: move |event: MouseEvent| event.prevent_default(),
                        on_click: move |_| on_open.call(true),
                        {t!("Open beside")}
                    }
                }
            }
        }
    }
}

#[component]
fn Hint(keys: Vec<&'static str>, children: Element) -> Element {
    rsx! {
        span { class: "sp-hint",
            for key in keys {
                Kbd { key: "{key}", keys: key }
            }
            {children}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(id: &str) -> KnowledgeHitValue {
        KnowledgeHitValue {
            id: id.to_owned(),
            source: KnowledgeSourceName::Wiki,
            source_label: String::new(),
            title: String::new(),
            heading: None,
            meta: None,
            snippet: Vec::new(),
            excerpt: Vec::new(),
            description: None,
            target: None,
        }
    }

    fn items() -> Vec<Item> {
        [("top", -1), ("a1", 0), ("a2", 0), ("b1", 1)].map(|(id, group)| Item::Hit { hit: Box::new(hit(id)), group }).to_vec()
    }

    #[test]
    fn 화살표는_처음과_끝에서_멈춘다() {
        let items = items();
        let key = |to| moved(&items, to).map(Item::key).unwrap_or_default();
        assert_eq!((key(-1), key(2), key(9)), ("top".to_owned(), "a2".to_owned(), "b1".to_owned()));
        assert!(moved(&[], 0).is_none());
    }

    #[test]
    fn 명령_화살표는_분류의_처음으로_건너뛴다() {
        let items = items();
        let key = |here, down| jumped(&items, here, down).map(Item::key);
        assert_eq!(key(-1, true).as_deref(), Some("a1"));
        assert_eq!(key(0, true).as_deref(), Some("b1"));
        assert_eq!(key(1, true), None);
        assert_eq!(key(1, false).as_deref(), Some("a1"));
        assert_eq!(key(0, false).as_deref(), Some("top"));
    }
}
