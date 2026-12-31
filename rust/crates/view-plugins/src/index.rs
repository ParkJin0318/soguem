use std::collections::HashMap;
use std::rc::Rc;

use shared_protocol::intents::{PluginsDocument, PluginsRefresh, PluginsSearch};
use shared_protocol::{
    Intent, PluginCompanionValue, PluginDocumentArgs, PluginDocumentKind, PluginDocumentSummaryValue, PluginDocumentValue, PluginPackScope, PluginPackValue,
    PluginSearchArgs, PluginsStateValue, Topic, topics,
};
use ui_base::prelude::dioxus_elements::events::{onclick, onkeydown};
use ui_base::prelude::*;
use ui_kit::icons::{Bot, File, FolderOpen, Package, RefreshCw, Search, Sparkles, UserRound};
use ui_kit::ui::{
    Badge, BadgeVariant, BreadcrumbItem, Breadcrumbs, ClickableCard, EmptyState, Grid, GridColumns, GridRepeat, Heading, Item, ItemAlign, ItemDensity, List,
    ListEdge, ListItem, MetadataColumns, MetadataList, MetadataListItem, MetadataOrientation, Section, SectionSide, SectionVariant, SpacingStep, Table,
    TableBodyRow, TableColumn, TableColumnWidth, TableDensity, TableDividers, TableIdKey, TableItem, TablePlugin, TableVerticalAlign, Text, TextColor,
    TextInput, TextType,
};
use ui_kit::{
    Appear, Button, ButtonVariant, Chip, CollapsibleCard, DetailBar, DetailColumn, IconButton, InlineError, ListColumn, ListDetail, Markdown, PageHeader,
    ReadingHeader, Size, Spinner, day_time,
};

use crate::fixture_route::plugins_fixture_requested;

#[derive(Clone, PartialEq)]
enum Selection {
    Pack(String),
    Document(String),
}

#[derive(Clone, PartialEq)]
struct Entry {
    document: PluginDocumentSummaryValue,
    pack: Rc<PluginPackValue>,
}

#[derive(PartialEq)]
struct Shelf {
    packs: Vec<Rc<PluginPackValue>>,
    entries: HashMap<String, Entry>,
}

fn shelf(state: Option<&PluginsStateValue>) -> Shelf {
    let packs: Vec<Rc<PluginPackValue>> =
        state.into_iter().flat_map(|state| state.catalog.iter().flatten().chain(&state.users)).map(|pack| Rc::new(pack.clone())).collect();
    let documents = packs.iter().flat_map(|pack| pack.agents.iter().chain(&pack.skills).map(move |document| (document, pack)));
    let entries = documents.map(|(document, pack)| (document.id.clone(), Entry { document: document.clone(), pack: pack.clone() })).collect();
    Shelf { packs, entries }
}

fn is_press(event: &KeyboardEvent) -> bool {
    match event.key() {
        Key::Enter => true,
        Key::Character(text) => text == " ",
        _ => false,
    }
}

#[component]
pub fn PluginsView(active: bool) -> Element {
    let _ = active;
    let core = use_core();
    let intents = use_intent();
    let state = use_topic::<PluginsStateValue>(topics::Plugins::NAME);
    let mut selection = use_signal(|| None::<Selection>);
    let mut reading = use_signal(|| false);
    let mut search_text = use_signal(String::new);

    use_mount(move || {
        if plugins_fixture_requested()
            && let Some(client) = core.daemon_client()
        {
            spawn(async move {
                ui_base::sleep(0).await;
                crate::dev_fixture::install(&client);
            });
        }
    });
    let refresh = move |_| intents.send_keyed(PluginsRefresh::NAME, json!({}), PluginsRefresh::NAME);
    use_mount(move || intents.send(PluginsRefresh::NAME, json!({})));

    let shelves = use_memo(move || Rc::new(shelf(state.read().as_ref())));
    let Shelf { packs, entries } = &*shelves();
    let (catalog, users, refreshing) =
        state.read().as_ref().map_or((None, Vec::new(), false), |state| (state.catalog.clone(), state.users.clone(), state.refreshing));
    let nothing = catalog.as_ref().is_some_and(Vec::is_empty) && users.is_empty();

    let text = search_text();
    let query = jskit::text::trim(&text).to_owned();
    let searching = character_count(&query) >= 2;
    let hits = use_query_with::<Vec<String>>(PluginsSearch::NAME, searching.then_some(PluginSearchArgs { query }), (catalog.clone(), users.clone()));

    let mut select = move |next: Selection| {
        selection.set(Some(next));
        reading.set(true);
    };
    let open_pack = use_callback(move |id: String| select(Selection::Pack(id)));
    let open_document = use_callback(move |id: String| select(Selection::Document(id)));

    let current = selection();
    let selected_pack = match &current {
        Some(Selection::Pack(id)) => packs.iter().find(|pack| pack.id == *id).cloned(),
        _ => None,
    };
    let selected_entry = match &current {
        Some(Selection::Document(id)) => entries.get(id).cloned(),
        _ => None,
    };
    let shown = reading() && (selected_pack.is_some() || selected_entry.is_some());

    let trail = match (&selected_pack, &selected_entry) {
        (Some(pack), _) => rsx! {
            Breadcrumbs { label: t!("Location"), class: "plugin-crumbs",
                BreadcrumbItem { is_current: true, "{pack.title}" }
            }
        },
        (None, Some(Entry { document, pack })) => {
            let id = pack.id.clone();
            rsx! {
                Breadcrumbs { label: t!("Location"), class: "plugin-crumbs",
                    BreadcrumbItem { on_click: move |_| open_pack.call(id.clone()), "{pack.title}" }
                    BreadcrumbItem { is_current: true, "{document.name}" }
                }
            }
        }
        (None, None) => rsx! {},
    };

    let found = match hits.data().filter(|_| searching) {
        _ if !searching => rsx! {},
        None => rsx! { div { class: "plugin-note", Spinner {} } },
        Some(ids) if ids.is_empty() => rsx! {
            Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, class: "plugin-note", {t!("No matching documents.")} }
        },
        Some(ids) => rsx! {
            div { role: "listbox", "aria-label": t!("Found documents"), class: "plugin-hits ui-swap",
                for entry in ids.iter().filter_map(|id| entries.get(id)).cloned() {
                    Hit {
                        key: "{entry.document.id}",
                        current: current == Some(Selection::Document(entry.document.id.clone())),
                        entry,
                        on_open: open_document,
                    }
                }
            }
        },
    };

    rsx! {
        div { class: "plugins",
            ListDetail { open: shown, on_back: move |_| reading.set(false), back_label: t!("Plugins"),
                ListColumn { label: t!("Packs and documents"),
                    PageHeader {
                        title: rsx! { {t!("Plugins")} },
                        divider: false,
                        subtitle: rsx! { {t!("Agent and skill documents loaded into sessions. Skill packs bundled with the app and this Mac's global collections.")} },
                        IconButton { label: t!("Reload the list."), pending: refreshing, on_click: refresh, RefreshCw { size: 16.0 } }
                    }
                    div { class: "plugin-search",
                        TextInput {
                            label: t!("Find documents"),
                            is_label_hidden: true,
                            placeholder: t!("Find documents (2+ characters)"),
                            width: "100%",
                            start_icon: rsx! { Search { size: 16.0 } },
                            has_clear: true,
                            value: text,
                            on_change: move |next| search_text.set(next),
                        }
                    }
                    div { class: "plugin-list",
                        {found}
                        div { hidden: searching,
                            match catalog {
                                None => rsx! { div { class: "plugin-note", Spinner { size: 18.0 } } },
                                Some(_) if nothing => rsx! {
                                    EmptyState {
                                        class: "plugin-empty",
                                        title: rsx! { {t!("Can't find the packs folder")} },
                                        description: rsx! { {t!("Check the soguem repo path in Settings.")} },
                                    }
                                },
                                Some(catalog) => rsx! { Overview { catalog, users, on_open_pack: open_pack } },
                            }
                        }
                    }
                }
                DetailColumn { bar: rsx! { DetailBar { {trail} } },
                    if let Some(pack) = selected_pack {
                        for pack in [pack] {
                            Appear { key: "pack:{pack.id}", class: "plugin-pane", PackDetail { pack, on_open_document: open_document } }
                        }
                    } else if let Some(entry) = selected_entry {
                        for entry in [entry] {
                            Appear { key: "{entry.document.id}", class: "plugin-pane",
                                DocumentDetail { document: entry.document, pack: entry.pack, on_open_pack: open_pack }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Hit(entry: Entry, current: bool, on_open: EventHandler<String>) -> Element {
    let Entry { document: hit, pack } = entry;
    let clicked = hit.id.clone();
    let pressed = hit.id.clone();
    rsx! {
        Item {
            r#as: "div",
            role: "option",
            tabindex: 0,
            aria_selected: current,
            is_selected: current,
            density: ItemDensity::Compact,
            align: ItemAlign::FirstLine,
            class: "plugin-hit",
            on_click: move |_| on_open.call(clicked.clone()),
            on_key_down: move |event: KeyboardEvent| {
                if is_press(&event) {
                    event.prevent_default();
                    on_open.call(pressed.clone());
                }
            },
            start_content: rsx! { KindIcon { kind: hit.kind } },
            label: rsx! { Text { r#type: TextType::Label, max_lines: 1, "{hit.name}" } },
            description: rsx! {
                span { class: "plugin-hit-text",
                    if let Some(summary) = hit.summary.filter(|summary| !summary.is_empty()) {
                        Text { r#type: TextType::Supporting, color: TextColor::Secondary, max_lines: 2, "{summary}" }
                    }
                    Text { r#type: TextType::Supporting, color: TextColor::Secondary, max_lines: 1, "{hit.id}" }
                }
            },
            end_content: rsx! {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, max_lines: 1, class: "plugin-hit-pack", title: "{pack.title}", "{pack.title}" }
            },
        }
    }
}

#[component]
fn KindIcon(kind: PluginDocumentKind) -> Element {
    match kind {
        PluginDocumentKind::Agent => rsx! { Bot { size: 16.0 } },
        PluginDocumentKind::Skill => rsx! { Sparkles { size: 16.0 } },
    }
}

#[component]
fn ScopeIcon(scope: PluginPackScope, #[props(default = 16.0)] size: f64) -> Element {
    match scope {
        PluginPackScope::User => rsx! { UserRound { size } },
        PluginPackScope::Pack => rsx! { Package { size } },
    }
}

#[component]
fn Group(title: String, trailing: Option<String>, children: Element) -> Element {
    rsx! {
        Section { variant: SectionVariant::Transparent, padding: 0, "aria-label": "{title}",
            div { class: "plugin-group",
                div { class: "plugin-group-head",
                    Heading { level: 3, "{title}" }
                    if let Some(trailing) = trailing {
                        Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, "{trailing}" }
                    }
                }
                {children}
            }
        }
    }
}

const CARDS: GridColumns = GridColumns::Fluid { min_width: 240.0, max: Some(3.0), repeat: GridRepeat::Fill };

#[component]
fn Overview(catalog: Vec<PluginPackValue>, users: Vec<PluginPackValue>, on_open_pack: EventHandler<String>) -> Element {
    rsx! {
        div { class: "plugin-overview",
            if !catalog.is_empty() {
                Group { title: t!("Packs"), trailing: "server/packs/",
                    Grid { columns: CARDS, gap: SpacingStep::S3,
                        for pack in catalog {
                            PackCard { key: "{pack.id}", pack, on_open: on_open_pack }
                        }
                    }
                }
            }
            for user in users {
                Group { key: "{user.id}", title: user.title.clone(), trailing: user.id.clone(),
                    Grid { columns: CARDS, gap: SpacingStep::S3, PackCard { pack: user, on_open: on_open_pack } }
                }
            }
        }
    }
}

#[component]
fn VersionBadge(version: Option<String>) -> Element {
    let Some(version) = version.filter(|version| !version.is_empty()) else { return rsx! {} };
    rsx! { Badge { variant: BadgeVariant::Neutral, label: format!("v{version}") } }
}

#[component]
fn PackCard(pack: PluginPackValue, on_open: EventHandler<String>) -> Element {
    let id = pack.id;
    rsx! {
        ClickableCard {
            label: t!("Open {title} info", title = pack.title.clone()),
            padding: 4,
            on_click: move |_| on_open.call(id.clone()),
            class: "plugin-card",
            div { class: "plugin-card-body",
                div { class: "plugin-card-head",
                    span { class: "plugin-card-icon", ScopeIcon { scope: pack.scope, size: 14.0 } }
                    Heading { level: 4, max_lines: 1, "{pack.title}" }
                    VersionBadge { version: pack.version }
                }
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, max_lines: 2, class: "plugin-card-text",
                    {pack.description.unwrap_or(pack.root)}
                }
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, "{pack.counts_label}" }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
struct DocumentRecord(PluginDocumentSummaryValue);

impl TableItem for DocumentRecord {
    fn field(&self, key: &str) -> Option<Value> {
        (key == "id").then(|| self.0.id.clone().into())
    }
}

fn column(key: &str, header: String, width: TableColumnWidth, cell: fn(PluginDocumentSummaryValue) -> Element) -> TableColumn<DocumentRecord> {
    TableColumn {
        key: key.to_owned(),
        header: Some(rsx! { "{header}" }),
        width: Some(width),
        render_cell: Some(Callback::new(move |DocumentRecord(row)| cell(row))),
    }
}

fn document_columns() -> Vec<TableColumn<DocumentRecord>> {
    let share = |value: f64, min_width: f64| TableColumnWidth::Proportional { value, min_width: Some(min_width) };
    vec![
        column("name", t!("Name"), share(2.0, 180.0), |row| {
            rsx! { span { class: "plugin-doc-name", KindIcon { kind: row.kind } Text { r#type: TextType::Label, max_lines: 1, "{row.name}" } } }
        }),
        column("kindLabel", t!("Kind"), TableColumnWidth::Pixel { value: 96.0 }, |row| {
            rsx! { Text { r#type: TextType::Supporting, color: TextColor::Secondary, "{row.kind_label}" } }
        }),
        column("summary", t!("Summary"), share(4.0, 200.0), |row| {
            let text = row.summary.clone().unwrap_or_default();
            rsx! { span { title: row.summary, Text { r#type: TextType::Supporting, color: TextColor::Secondary, max_lines: 1, "{text}" } } }
        }),
        column("modifiedAt", tc!("plugins", "Modified"), TableColumnWidth::Pixel { value: 120.0 }, |row| {
            rsx! { Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, {day_time(&row.modified_at)} } }
        }),
    ]
}

fn openable(on_open: EventHandler<String>) -> TablePlugin<DocumentRecord> {
    let transform = move |(row, DocumentRecord(item), _): (TableBodyRow, DocumentRecord, i64)| {
        let clicked = item.id.clone();
        let mut html_props = row.html_props;
        html_props.extend([
            onclick(move |_: MouseEvent| on_open.call(clicked.clone())),
            onkeydown(move |event: KeyboardEvent| {
                if is_press(&event) {
                    event.prevent_default();
                    on_open.call(item.id.clone());
                }
            }),
            Attribute::new("tabindex", 0, None, false),
        ]);
        TableBodyRow { html_props, class: Some(classes!(row.class, "plugin-doc-row")), children: row.children }
    };
    TablePlugin { transform_body_row: Some(Callback::new(transform)) }
}

#[component]
fn RevealButton(path: String) -> Element {
    let Some(shell) = shell::bridge() else { return rsx! {} };
    let reveal = move |_| {
        let _ = shell.reveal_path(&path);
    };
    rsx! {
        Button { variant: ButtonVariant::Ghost, size: Size::Sm, on_click: reveal,
            FolderOpen { size: 14.0 }
            {t!("Show in Finder")}
        }
    }
}

#[component]
fn PackDetail(pack: Rc<PluginPackValue>, on_open_document: EventHandler<String>) -> Element {
    let columns = use_hook(document_columns);
    let open = use_hook(|| openable(on_open_document));
    let documents: Vec<DocumentRecord> = pack.agents.iter().chain(&pack.skills).cloned().map(DocumentRecord).collect();
    let description = pack.description.clone().filter(|description| !description.is_empty());
    rsx! {
        div { class: "plugin-scroll",
            div { class: "plugin-page page-column",
                div { class: "plugin-page-head",
                    div { class: "plugin-page-title",
                        span { class: "plugin-card-icon", ScopeIcon { scope: pack.scope, size: 16.0 } }
                        Heading { level: 2, max_lines: 1, "{pack.id}" }
                        VersionBadge { version: pack.version.clone() }
                    }
                    RevealButton { path: pack.root.clone() }
                }
                if let Some(description) = description {
                    Text { r#as: "p", color: TextColor::Secondary, class: "plugin-page-text selectable", "{description}" }
                }
                MetadataList { orientation: MetadataOrientation::Horizontal, class: "plugin-page-meta",
                    if !pack.counts_label.is_empty() {
                        MetadataListItem { label: rsx! { {t!("Documents")} }, "{pack.counts_label}" }
                    }
                    MetadataListItem { label: rsx! { {t!("Path")} },
                        span { class: "selectable plugin-value", title: "{pack.root}", "{pack.root}" }
                    }
                }
                Group { title: t!("Documents"), trailing: documents.len().to_string(),
                    if documents.is_empty() {
                        Text { r#as: "div", r#type: TextType::Body, color: TextColor::Secondary, {t!("No agent or skill documents.")} }
                    } else {
                        Table {
                            aria_label: t!("Documents in {id}", id = pack.id.clone()),
                            density: TableDensity::Compact,
                            dividers: TableDividers::Rows,
                            has_hover: true,
                            vertical_align: TableVerticalAlign::Middle,
                            data: documents,
                            columns,
                            id_key: TableIdKey::Field("id".to_owned()),
                            plugins: indexmap::IndexMap::from([("open".to_owned(), open)]),
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn DocumentDetail(document: PluginDocumentSummaryValue, pack: Rc<PluginPackValue>, on_open_pack: EventHandler<String>) -> Element {
    let content =
        use_query_with::<PluginDocumentValue>(PluginsDocument::NAME, Some(PluginDocumentArgs { id: document.id.clone() }), document.modified_at.clone());
    let pack_id = pack.id.clone();
    let kind = document.kind;
    let body = match (content.data(), content.error().filter(|error| !error.is_empty())) {
        (Some(content), _) => rsx! { Markdown { source: content.body } },
        (None, Some(error)) => rsx! { InlineError { message: error } },
        (None, None) => rsx! { Spinner {} },
    };
    rsx! {
        ReadingHeader {
            title: rsx! {
                span { class: "truncate", "{document.name}" }
                Badge { variant: BadgeVariant::Neutral, icon: rsx! { KindIcon { kind } }, label: document.kind_label.clone() }
            },
            meta: rsx! {
                button {
                    r#type: "button",
                    class: "plugin-pack-link",
                    onclick: move |_| on_open_pack.call(pack_id.clone()),
                    title: t!("Open {title} info", title = pack.title.clone()),
                    ScopeIcon { scope: pack.scope, size: 12.0 }
                    "{pack.title}"
                }
                span { class: "truncate", "{document.id}" }
                span { flex: "none", {day_time(&document.modified_at)} }
            },
            actions: shell::bridge().map(|_| rsx! { RevealButton { path: document.file_path.clone() } }),
        }
        div { class: "plugin-scroll",
            div { class: "readable reading-body plugin-reading",
                Facts { document: document.clone() }
                {body}
                if !document.companions.is_empty() {
                    CollapsibleCard { title: t!("Companion files"), count: document.companions.len() as i64,
                        List { density: ItemDensity::Compact, edge: ListEdge::Outset,
                            for file in document.companions {
                                Companion { key: "{file.rel_path}", file }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Companion(file: PluginCompanionValue) -> Element {
    let path = file.file_path;
    let reveal = use_callback(move |_: MouseEvent| {
        if let Some(shell) = shell::bridge() {
            let _ = shell.reveal_path(&path);
        }
    });
    rsx! {
        ListItem {
            label: rsx! { "{file.rel_path}" },
            start_content: rsx! { File { size: 16.0 } },
            end_content: rsx! {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, "{file.size_label}" }
            },
            on_click: shell::bridge().map(|_| reveal),
        }
    }
}

#[component]
fn Chips(items: Vec<String>) -> Element {
    rsx! {
        for (key, item) in with_keys(items, String::clone) {
            Chip { key: "{key}", "{item}" }
        }
    }
}

#[component]
fn Facts(document: PluginDocumentSummaryValue) -> Element {
    let PluginDocumentSummaryValue { summary, chips, lists, unknown, .. } = document;
    let summary = summary.filter(|summary| !summary.is_empty());
    let listed = !lists.is_empty() || !unknown.is_empty();
    if summary.is_none() && chips.is_empty() && !listed {
        return rsx! {};
    }
    rsx! {
        Section {
            variant: SectionVariant::Transparent,
            padding: 0,
            dividers: vec![SectionSide::Bottom],
            padding_block_end: SpacingStep::S4,
            "aria-label": t!("Document info"),
            div { class: "plugin-facts",
                if let Some(summary) = summary {
                    Text { r#as: "div", r#type: TextType::Body, color: TextColor::Secondary, class: "selectable", "{summary}" }
                }
                if !chips.is_empty() {
                    div { class: "plugin-flow", Chips { items: chips } }
                }
                if listed {
                    MetadataList { columns: MetadataColumns::Single,
                        for (key, list) in with_keys(lists, |list| list.label.clone()) {
                            MetadataListItem { key: "{key}", label: rsx! { "{list.label}" }, span { class: "plugin-flow", Chips { items: list.items } } }
                        }
                        for (key, field) in with_keys(unknown, |field| field.key.clone()) {
                            MetadataListItem { key: "{key}", label: rsx! { "{field.key}" }, span { class: "selectable plugin-value", "{field.text}" } }
                        }
                    }
                }
            }
        }
    }
}
