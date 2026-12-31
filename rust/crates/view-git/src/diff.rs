use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::rc::Rc;

use dioxus::html::input_data::MouseButton;
use shared_protocol::{GIT_INTENTS, GitDiffArgs, GitDiffKind, GitDiffLine, GitDiffSource, GitDiffValue, GitInclusion, GitSubmoduleDiff, GitSubmoduleTone};
use shared_session::{DiffLine, DiffLineKind};
use ui_base::icons::{AlertTriangle, Check, ExternalLink, FileQuestion, FolderGit2, GitCommitHorizontal, Info, Minus, Plus};
use ui_base::prelude::*;
use ui_kit::ui::{
    Banner, BannerContainer, BannerStatus, Code, EmptyState, Heading, List, ListItem, Text, TextColor, TextType, Toolbar, ToolbarSide, ToolbarSize,
};
use ui_kit::{
    Button, ConfirmDialog, ContextMenu, ContextMenuAt, CopyButton, Empty, InlineError, MenuItem, Size, Spinner, TabOption, Tabs, TabsVariant, Toggle,
    VirtualItem, VirtualList, write_clipboard,
};
use ui_session::{highlighted, language_for_path, split_rows};

use crate::image_diff::{ImageDiff, ImageMode};
use crate::parts::IncludeBox;
use crate::workbench::EntryPane;

jskit::string_enum! {
    pub enum DiffLayout { Unified = "unified", Split = "split" }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DiffView {
    pub layout: DiffLayout,
    pub hide_whitespace: bool,
    pub image_mode: ImageMode,
}

pub const DEFAULT_VIEW: DiffView = DiffView { layout: DiffLayout::Unified, hide_whitespace: false, image_mode: ImageMode::TwoUp };

#[derive(Clone, Copy, PartialEq)]
pub struct GitDiff {
    pub query: Query<GitDiffValue>,
    pub show_large: EventHandler<()>,
}

fn diff_target(source: &GitDiffSource, path: &str) -> String {
    format!("{}\0{path}", jskit::json::stringify(source))
}

pub fn use_git_diff(args: Option<GitDiffArgs>, deps: impl PartialEq + 'static) -> GitDiff {
    let mut forced = use_signal(|| None::<String>);
    let target = args.as_ref().map(|args| diff_target(&args.source, &args.path));
    let force = target.is_some() && *forced.read() == target;
    let query = use_query_with(GIT_INTENTS.diff, args.map(|args| GitDiffArgs { force: force.then_some(true), ..args }), deps);
    let show_large = use_callback(move |()| forced.set(target.clone()));
    GitDiff { query, show_large }
}

#[derive(Clone, Debug, PartialEq)]
pub struct IncludeLines {
    pub lines: Vec<i64>,
    pub include: bool,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiscardLines {
    pub lines: Vec<i64>,
    pub version: String,
}

fn view_options(diff: Option<&GitDiffValue>, view: DiffView, on_view: EventHandler<DiffView>) -> Option<Element> {
    match diff.map(|diff| diff.kind) {
        Some(GitDiffKind::Image) => {
            let both = diff.and_then(|diff| diff.image.as_ref()).is_some_and(|image| image.before.is_some() && image.after.is_some());
            both.then(|| {
                let options = vec![
                    TabOption::new(ImageMode::TwoUp, t!("2-up")),
                    TabOption::new(ImageMode::Swipe, t!("Swipe")),
                    TabOption::new(ImageMode::Onion, t!("Onion skin")),
                    TabOption::new(ImageMode::Difference, t!("Difference")),
                ];
                rsx! {
                    Tabs {
                        id: "git-image-mode",
                        variant: TabsVariant::Segmented,
                        options,
                        value: view.image_mode,
                        on_change: move |image_mode| on_view.call(DiffView { image_mode, ..view }),
                    }
                }
            })
        }
        None | Some(GitDiffKind::Text | GitDiffKind::Large | GitDiffKind::Notice) => {
            let options = vec![TabOption::new(DiffLayout::Unified, t!("Unified")), TabOption::new(DiffLayout::Split, t!("Split"))];
            Some(rsx! {
                Toggle {
                    checked: view.hide_whitespace,
                    on_change: move |hide_whitespace| on_view.call(DiffView { hide_whitespace, ..view }),
                    label: t!("Hide whitespace changes"),
                }
                Tabs {
                    id: "git-diff-layout",
                    variant: TabsVariant::Segmented,
                    options,
                    value: view.layout,
                    on_change: move |layout| on_view.call(DiffView { layout, ..view }),
                }
            })
        }
        Some(GitDiffKind::Binary | GitDiffKind::Submodule) => None,
    }
}

#[component]
pub fn DiffPane(
    title: Element,
    path: String,
    query: Query<GitDiffValue>,
    on_show_large: EventHandler<()>,
    view: DiffView,
    on_view: EventHandler<DiffView>,
    actions: Option<Element>,
    on_open_file: Option<EventHandler<()>>,
    on_open_submodule: Option<EventHandler<String>>,
    on_include: Option<EventHandler<IncludeLines>>,
    on_discard: Option<EventHandler<DiscardLines>>,
) -> Element {
    let diff = query.data();
    let options = view_options(diff.as_ref(), view, on_view);
    let end_content = (actions.is_some() || options.is_some()).then(|| {
        rsx! {
            {actions}
            if let Some(options) = options {
                div { class: "git-diff-options", {options} }
            }
        }
    });
    let error = query.error();
    rsx! {
        EntryPane { class: "git-diff",
            Toolbar {
                class: "git-diff-head",
                label: t!("Diff tools"),
                size: ToolbarSize::Sm,
                gap: 2,
                dividers: vec![ToolbarSide::Bottom],
                start_content: rsx! { div { class: "git-diff-path truncate", {title} } },
                end_content,
            }
            if let Some(message) = error {
                div { class: "git-pad", InlineError { message, on_retry: move |()| query.refetch() } }
            } else if let Some(diff) = diff {
                DiffBody { diff, path, view, on_show_large, on_open_file, on_open_submodule, on_include, on_discard }
            } else {
                div { class: "git-center", Spinner {} }
            }
        }
    }
}

#[component]
fn DiffBody(
    diff: GitDiffValue,
    path: String,
    view: DiffView,
    on_show_large: EventHandler<()>,
    on_open_file: Option<EventHandler<()>>,
    on_open_submodule: Option<EventHandler<String>>,
    on_include: Option<EventHandler<IncludeLines>>,
    on_discard: Option<EventHandler<DiscardLines>>,
) -> Element {
    let message = diff.message.clone().unwrap_or_default();
    match diff.kind {
        GitDiffKind::Image => match diff.image {
            None => rsx! { Empty { title: t!("Couldn't load the image.") } },
            Some(image) => rsx! { ImageDiff { image, mode: view.image_mode } },
        },
        GitDiffKind::Binary => rsx! { BinaryPanel { diff, on_open_file } },
        GitDiffKind::Submodule => match diff.submodule {
            None => rsx! { Empty { title: t!("Couldn't read the submodule.") } },
            Some(submodule) => rsx! { SubmodulePanel { submodule, on_open_submodule } },
        },
        GitDiffKind::Large => rsx! {
            div { class: "git-panel",
                EmptyState {
                    is_compact: true,
                    icon: rsx! { FileQuestion { size: 24 } },
                    title: rsx! { "{message}" },
                    actions: rsx! { Button { on_click: move |_| on_show_large.call(()), {t!("Show anyway")} } },
                }
            }
        },
        GitDiffKind::Notice => rsx! {
            div { class: "git-panel",
                EmptyState { is_compact: true, icon: rsx! { Info { size: 24 } }, title: rsx! { "{message}" } }
            }
        },
        GitDiffKind::Text => {
            let warnings = diff.warnings.unwrap_or_default();
            rsx! {
                for (key, warning) in with_keys(warnings, String::clone) {
                    Banner {
                        key: "{key}",
                        class: "git-banner",
                        container: BannerContainer::Section,
                        status: BannerStatus::Warning,
                        title: rsx! { "{warning}" },
                    }
                }
                if diff.truncated == Some(true) {
                    Banner {
                        class: "git-banner",
                        container: BannerContainer::Section,
                        status: BannerStatus::Info,
                        title: rsx! { {t!("This diff is too large, so only the beginning is shown. Line selection is off.")} },
                    }
                }
                if view.hide_whitespace && on_include.is_some() {
                    Banner {
                        class: "git-banner",
                        container: BannerContainer::Section,
                        status: BannerStatus::Info,
                        title: rsx! { {t!("You can't select lines while whitespace changes are hidden.")} },
                    }
                }
                Lines {
                    lines: Rc::new(diff.lines),
                    version: diff.version,
                    path,
                    layout: view.layout,
                    selectable: diff.selectable && on_include.is_some(),
                    discardable: diff.selectable && on_discard.is_some(),
                    on_include,
                    on_discard,
                }
            }
        }
    }
}

#[component]
fn BinaryPanel(diff: GitDiffValue, on_open_file: Option<EventHandler<()>>) -> Element {
    let before = diff.binary.as_ref().and_then(|binary| binary.before_label.clone()).map(|label| t!("Before {beforeLabel}", beforeLabel = label));
    let after = diff.binary.as_ref().and_then(|binary| binary.after_label.clone()).map(|label| t!("After {afterLabel}", afterLabel = label));
    let sizes = before.into_iter().chain(after).collect::<Vec<_>>().join(" → ");
    let title = diff.message.unwrap_or_default();
    let openable = diff.binary.is_some_and(|binary| binary.openable);
    rsx! {
        div { class: "git-panel",
            EmptyState {
                is_compact: true,
                icon: rsx! { FileQuestion { size: 24 } },
                title: rsx! { "{title}" },
                description: (!sizes.is_empty()).then(|| rsx! { "{sizes}" }),
                actions: on_open_file.filter(|_| openable).map(|on_open_file| rsx! {
                    Button { on_click: move |_| on_open_file.call(()), ExternalLink { size: 14 } {t!("Open in default app")} }
                }),
            }
        }
    }
}

fn submodule_icon(tone: GitSubmoduleTone) -> Element {
    match tone {
        GitSubmoduleTone::Info => rsx! { Info { size: 16 } },
        GitSubmoduleTone::Modified => rsx! { GitCommitHorizontal { size: 16 } },
        GitSubmoduleTone::Added => rsx! { Plus { size: 16 } },
        GitSubmoduleTone::Removed => rsx! { Minus { size: 16 } },
        GitSubmoduleTone::Changes => rsx! { AlertTriangle { size: 16 } },
    }
}

#[component]
fn SubmodulePanel(submodule: GitSubmoduleDiff, on_open_submodule: Option<EventHandler<String>>) -> Element {
    let open = submodule.open_path.clone().zip(on_open_submodule);
    rsx! {
        div { class: "git-panel", "data-align": "start",
            Heading { level: 3, {t!("Submodule changes")} }
            div { class: "git-submodule",
                for (key, line) in with_keys(submodule.lines.iter(), |line| line.text.clone()) {
                    div { key: "{key}", class: "git-submodule-line", "data-tone": "{line.tone}",
                        span { class: "git-submodule-icon", {submodule_icon(line.tone)} }
                        span { class: "git-submodule-text",
                            "{line.text}"
                            if let Some(shas) = line.shas.as_ref().filter(|shas| !shas.is_empty()) {
                                span { class: "git-submodule-shas",
                                    for (index , sha) in shas.iter().enumerate() {
                                        span { key: "{index}:{sha}", class: "git-submodule-sha",
                                            if index > 0 {
                                                Text { r#type: TextType::Supporting, color: TextColor::Secondary, "→" }
                                            }
                                            Code { title: "{sha}", {jskit::text::slice(sha, 0, 7)} }
                                            CopyButton { text: sha.clone() }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if submodule.lines.is_empty() {
                    Text { color: TextColor::Secondary, {t!("The submodule still points to the same commit.")} }
                }
            }
            if let Some((path, on_open_submodule)) = open {
                List { class: "git-suggests", has_dividers: true,
                    ListItem {
                        start_content: rsx! { span { class: "git-suggest-icon", FolderGit2 { size: 16 } } },
                        label: rsx! { {t!("Open submodule as a repository")} },
                        description: rsx! { {t!("Adds it to the list so you can view and commit changes inside the submodule.")} },
                        end_content: rsx! {
                            Button { size: Size::Sm, on_click: move |_| on_open_submodule.call(path.clone()), {t!("Open repository")} }
                        },
                    }
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum DiffRow {
    Gap { key: String, line: GitDiffLine },
    Line(GitDiffLine),
    Pair { key: String, left: Option<GitDiffLine>, right: Option<GitDiffLine> },
}

impl DiffRow {
    fn key(&self) -> String {
        match self {
            DiffRow::Line(line) => line.id.to_string(),
            DiffRow::Gap { key, .. } | DiffRow::Pair { key, .. } => key.clone(),
        }
    }

    fn hunk(&self) -> Option<i64> {
        match self {
            DiffRow::Gap { line, .. } => line.hunk,
            DiffRow::Line(line) => line.hunk.filter(|_| line.kind != DiffLineKind::Context),
            DiffRow::Pair { left, right, .. } => {
                let is_context = left.as_ref().is_some_and(|line| line.kind == DiffLineKind::Context);
                [left, right].into_iter().flatten().find_map(|line| line.hunk).filter(|_| !is_context)
            }
        }
    }
}

fn plain_line(line: &GitDiffLine) -> DiffLine {
    DiffLine { id: line.id, kind: line.kind, text: line.text.clone(), old_number: line.old_number, new_number: line.new_number }
}

fn diff_rows(lines: &[GitDiffLine], layout: DiffLayout) -> Vec<DiffRow> {
    if layout == DiffLayout::Unified {
        return lines
            .iter()
            .map(
                |line| if line.kind == DiffLineKind::Gap { DiffRow::Gap { key: line.id.to_string(), line: line.clone() } } else { DiffRow::Line(line.clone()) },
            )
            .collect();
    }
    let known: HashMap<i64, &GitDiffLine> = lines.iter().map(|line| (line.id, line)).collect();
    let whole = |line: Option<DiffLine>| line.and_then(|line| known.get(&line.id).map(|line| (*line).clone()));
    let plain: Vec<DiffLine> = lines.iter().map(plain_line).collect();
    split_rows(&plain)
        .into_iter()
        .map(|row| match whole(row.gap) {
            Some(line) => DiffRow::Gap { key: row.key, line },
            None => DiffRow::Pair { key: row.key, left: whole(row.left), right: whole(row.right) },
        })
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Changed {
    ids: Vec<i64>,
    order: HashMap<i64, usize>,
    hunks: HashMap<i64, GitInclusion>,
}

fn changed_lines(lines: &[GitDiffLine]) -> Changed {
    let mut changed = Changed::default();
    for (line, included) in lines.iter().filter_map(|line| line.included.map(|included| (line, included))) {
        changed.order.insert(line.id, changed.ids.len());
        changed.ids.push(line.id);
        let Some(hunk) = line.hunk else { continue };
        let state = if included { GitInclusion::All } else { GitInclusion::None };
        changed
            .hunks
            .entry(hunk)
            .and_modify(|previous| {
                if *previous != state {
                    *previous = GitInclusion::Partial
                }
            })
            .or_insert(state);
    }
    changed
}

impl Changed {
    fn press(&self, anchor: Option<i64>, id: i64, included: bool, shift: bool) -> Option<Drag> {
        let to = *self.order.get(&id)?;
        let from = anchor.filter(|_| shift).and_then(|anchor| self.order.get(&anchor).copied()).unwrap_or(to);
        Some(Drag { include: !included, from, to })
    }
}

fn hunk_lines(lines: &[GitDiffLine], hunk: Option<i64>) -> impl Iterator<Item = &GitDiffLine> {
    lines.iter().filter(move |line| line.included.is_some() && line.hunk == hunk)
}

fn hunk_toggle(lines: &[GitDiffLine], hunk: Option<i64>) -> Option<(Vec<i64>, bool)> {
    let ids: Vec<i64> = hunk_lines(lines, hunk).map(|line| line.id).collect();
    let all = hunk_lines(lines, hunk).all(|line| line.included == Some(true));
    (!ids.is_empty()).then_some((ids, !all))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    include: bool,
    from: usize,
    to: usize,
}

impl Drag {
    fn span(self) -> RangeInclusive<usize> {
        self.from.min(self.to)..=self.from.max(self.to)
    }

    fn pending(self, index: Option<usize>) -> Option<bool> {
        index.filter(|index| self.span().contains(index)).map(|_| self.include)
    }

    fn picked(self, ids: &[i64]) -> Vec<i64> {
        ids.iter().copied().skip(*self.span().start()).take(self.span().count()).collect()
    }
}

#[derive(Clone, PartialEq)]
struct LineMenu {
    at: ContextMenuAt,
    line: GitDiffLine,
}

#[derive(Clone, PartialEq)]
struct Discarding {
    lines: Vec<i64>,
    title: String,
}

fn hunk_label(state: GitInclusion) -> String {
    if state == GitInclusion::All { t!("Exclude hunk") } else { t!("Include hunk") }
}

#[component]
fn Lines(
    lines: ReadSignal<Rc<Vec<GitDiffLine>>>,
    version: ReadSignal<String>,
    path: ReadSignal<String>,
    layout: ReadSignal<DiffLayout>,
    selectable: ReadSignal<bool>,
    discardable: ReadSignal<bool>,
    on_include: Option<EventHandler<IncludeLines>>,
    on_discard: Option<EventHandler<DiscardLines>>,
) -> Element {
    let mut anchor = use_hook(|| CopyValue::new(None::<i64>));
    let mut menu = use_signal(|| None::<LineMenu>);
    let mut discarding = use_signal(|| None::<Discarding>);
    let mut hover = use_signal(|| None::<i64>);
    let mut drag = use_signal(|| None::<Drag>);
    let language = use_memo(move || language_for_path(Some(&path.read())));
    let changed = use_memo(move || changed_lines(&lines.read()));
    let rows = use_memo(move || Rc::new(diff_rows(&lines.read(), layout())));

    let include = use_callback(move |(lines, include): (Vec<i64>, bool)| {
        if let Some(on_include) = on_include.filter(|_| *selectable.peek()) {
            on_include.call(IncludeLines { lines, include, version: version.peek().clone() });
        }
    });
    use_listener(Target::Document, "mouseup", false, move |_| {
        let Some(current) = *drag.peek() else { return };
        drag.set(None);
        if !*selectable.peek() {
            return;
        }
        let (ids, last) = {
            let changed = changed.peek();
            (current.picked(&changed.ids), changed.ids.get(current.to).copied())
        };
        anchor.set(last);
        if !ids.is_empty() {
            include.call((ids, current.include));
        }
    });

    let on_press = use_callback(move |(id, included, shift): (i64, bool, bool)| {
        if !*selectable.peek() {
            return;
        }
        let pressed = changed.peek().press(*anchor.peek(), id, included, shift);
        if pressed.is_some() {
            drag.set(pressed);
        }
    });
    let on_enter = use_callback(move |id: i64| {
        let Some(current) = *drag.peek() else { return };
        let index = changed.peek().order.get(&id).copied();
        if let Some(to) = index.filter(|to| *to != current.to) {
            drag.set(Some(Drag { to, ..current }));
        }
    });
    let on_hover = use_callback(move |hunk: Option<i64>| {
        if *hover.peek() != hunk {
            hover.set(hunk);
        }
    });
    let on_toggle = use_callback(move |hunk: i64| {
        let toggle = hunk_toggle(&lines.peek(), Some(hunk));
        if let Some(toggle) = toggle {
            include.call(toggle);
        }
    });
    let on_menu = use_callback(move |(event, line): (MouseEvent, GitDiffLine)| {
        if !*discardable.peek() || line.included.is_none() {
            return;
        }
        event.prevent_default();
        menu.set(Some(LineMenu { at: ContextMenuAt::pointer(&event), line }));
    });

    let line_row = move |line: &GitDiffLine, side: Option<Side>| {
        let pending = drag().and_then(|drag| drag.pending(changed.read().order.get(&line.id).copied()));
        rsx! {
            LineRow {
                line: line.clone(),
                side,
                language: language(),
                selectable: selectable(),
                pending,
                hunk_hover: line.hunk.is_some() && line.hunk == hover(),
                on_press,
                on_enter,
                on_menu,
            }
        }
    };
    let state_of = move |hunk: Option<i64>| hunk.and_then(|hunk| changed.read().hunks.get(&hunk).copied()).filter(|_| selectable());
    let handle = move |hunk: Option<i64>| {
        rsx! {
            if selectable() {
                HunkHandle { hunk, state: state_of(hunk), on_hover, on_toggle }
            }
        }
    };
    let render = move |row: VirtualItem<DiffRow>| match &*row {
        DiffRow::Gap { line, .. } => {
            rsx! {
                GapRow {
                    text: line.text.clone(),
                    hunk: line.hunk,
                    hunk_hover: line.hunk.is_some() && line.hunk == hover(),
                    state: state_of(line.hunk),
                    on_hover,
                    on_toggle,
                }
            }
        }
        DiffRow::Line(line) => rsx! {
            div { class: "git-unified-row",
                {line_row(line, None)}
                {handle(row.hunk())}
            }
        },
        DiffRow::Pair { left, right, .. } => {
            rsx! {
                div { class: "git-split-row",
                    if let Some(left) = left {
                        {line_row(left, Some(Side::Old))}
                    } else {
                        div { class: "git-line", "data-kind": "empty" }
                    }
                    {handle(row.hunk())}
                    if let Some(right) = right {
                        {line_row(right, Some(Side::New))}
                    } else {
                        div { class: "git-line", "data-kind": "empty" }
                    }
                }
            }
        }
    };

    let (at, items) = match menu() {
        None => (None, Vec::new()),
        Some(LineMenu { at, line }) => {
            let (id, hunk, text) = (line.id, line.hunk, line.text);
            let items = vec![
                MenuItem::new(t!("Discard line…"), move || discarding.set(Some(Discarding { lines: vec![id], title: t!("Discard this line") }))).danger(true),
                MenuItem::new(t!("Discard hunk…"), move || {
                    let lines = hunk_lines(&lines.peek(), hunk).map(|line| line.id).collect();
                    discarding.set(Some(Discarding { lines, title: t!("Discard this hunk") }));
                })
                .danger(true),
                MenuItem::new(t!("Copy line"), move || write_clipboard(&text)).divider(true),
            ];
            (Some(at), items)
        }
    };
    let discard = discarding();
    let title = discard.as_ref().map(|discard| discard.title.clone()).unwrap_or_default();
    rsx! {
        div { class: "git-code", "data-layout": "{layout}",
            VirtualList {
                class: "git-diff-lines selectable",
                items: rows(),
                overscan: 24,
                item_key: move |row: VirtualItem<DiffRow>| row.key(),
                estimate_size: move |_| 18.0,
                render,
            }
            ContextMenu { at, on_close: move |()| menu.set(None), items }
            ConfirmDialog {
                open: discard.is_some(),
                title,
                confirm_label: t!("Discard"),
                danger: true,
                message: rsx! { {t!("This reverts the change in the working tree. It doesn't go to the Trash, and you can't undo it.")} },
                on_close: move |()| discarding.set(None),
                on_confirm: move |()| {
                    if let Some((discard, on_discard)) = discard.clone().zip(on_discard) {
                        on_discard.call(DiscardLines { lines: discard.lines, version: version.peek().clone() });
                    }
                },
            }
        }
    }
}

#[component]
fn HunkHandle(hunk: Option<i64>, state: Option<GitInclusion>, on_hover: EventHandler<Option<i64>>, on_toggle: EventHandler<i64>) -> Element {
    let Some((hunk, state)) = hunk.zip(state) else {
        return rsx! { span { class: "git-handle", "data-state": "idle" } };
    };
    rsx! {
        span {
            class: "git-handle",
            "data-state": "{state}",
            role: "button",
            "aria-label": hunk_label(state),
            onmouseenter: move |_| on_hover.call(Some(hunk)),
            onmouseleave: move |_| on_hover.call(None),
            onmousedown: move |event| event.prevent_default(),
            onclick: move |_| on_toggle.call(hunk),
        }
    }
}

#[component]
fn GapRow(
    text: String,
    hunk: Option<i64>,
    hunk_hover: bool,
    state: Option<GitInclusion>,
    on_hover: EventHandler<Option<i64>>,
    on_toggle: EventHandler<i64>,
) -> Element {
    rsx! {
        div { class: "git-line", "data-kind": "gap", "data-hunk-hover": "{hunk_hover}",
            span { class: "git-gutter", "data-gap": "true",
                if let Some((hunk, state)) = hunk.zip(state) {
                    span {
                        class: "git-hunk-check",
                        onmouseenter: move |_| on_hover.call(Some(hunk)),
                        onmouseleave: move |_| on_hover.call(None),
                        IncludeBox { state, label: hunk_label(state), on_change: move |_| on_toggle.call(hunk) }
                    }
                }
            }
            span { class: "git-text", "{text}" }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Old,
    New,
}

fn line_mark(kind: DiffLineKind) -> &'static str {
    match kind {
        DiffLineKind::Added => "+",
        DiffLineKind::Removed => "−",
        _ => " ",
    }
}

#[component]
fn LineRow(
    line: ReadSignal<GitDiffLine>,
    side: Option<Side>,
    language: ReadSignal<String>,
    selectable: bool,
    pending: Option<bool>,
    hunk_hover: bool,
    on_press: EventHandler<(i64, bool, bool)>,
    on_enter: EventHandler<i64>,
    on_menu: EventHandler<(MouseEvent, GitDiffLine)>,
) -> Element {
    let body = use_memo(move || {
        let line = line.read();
        if line.text.is_empty() {
            rsx! { " " }
        } else {
            rsx! { {highlighted(&line.text, Some(&language.read()))} }
        }
    });
    let line = line();
    let pickable = selectable && line.included.is_some();
    let (id, own, kind) = (line.id, line.included == Some(true), line.kind);
    let included = pending.unwrap_or(own);
    let number = |number: Option<i64>| number.map(|number| number.to_string()).unwrap_or_default();
    let (old_number, new_number) = (number(line.old_number), number(line.new_number));
    let hovered = hunk_hover && kind != DiffLineKind::Context;
    rsx! {
        div {
            class: "git-line",
            "data-kind": "{kind}",
            "data-hunk-hover": "{hovered}",
            "data-included": pickable.then(|| included.to_string()),
            "data-pending": (pickable && pending.is_some()).then_some("true"),
            oncontextmenu: move |event| on_menu.call((event, line.clone())),
            span {
                class: "git-gutter",
                "data-selectable": "{pickable}",
                onmousedown: move |event| {
                    if !pickable || event.trigger_button() != Some(MouseButton::Primary) {
                        return;
                    }
                    event.prevent_default();
                    on_press.call((id, own, event.modifiers().shift()));
                },
                onmouseenter: move |_| {
                    if pickable {
                        on_enter.call(id);
                    }
                },
                if side != Some(Side::New) {
                    span { class: "git-num", "{old_number}" }
                }
                if side != Some(Side::Old) {
                    span { class: "git-num", "{new_number}" }
                }
                if selectable {
                    span { class: "git-tick",
                        if pickable && included {
                            Check { size: 12, stroke_width: 3 }
                        }
                    }
                }
            }
            span { class: "git-mark", {line_mark(kind)} }
            span { class: "git-text", {body()} }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn line(id: i64, kind: DiffLineKind, hunk: i64, included: Option<bool>) -> GitDiffLine {
        GitDiffLine { id, kind, text: format!("줄 {id}"), old_number: None, new_number: None, hunk: Some(hunk), included }
    }

    fn sample() -> Vec<GitDiffLine> {
        vec![
            line(1, DiffLineKind::Gap, 0, None),
            line(2, DiffLineKind::Context, 0, None),
            line(3, DiffLineKind::Removed, 0, Some(true)),
            line(4, DiffLineKind::Added, 0, Some(false)),
            line(5, DiffLineKind::Added, 0, Some(true)),
            line(6, DiffLineKind::Gap, 1, None),
            line(7, DiffLineKind::Added, 1, Some(true)),
        ]
    }

    #[test]
    fn 바뀐_줄의_차례와_덩어리의_포함_상태를_센다() {
        let changed = changed_lines(&sample());
        assert_eq!(changed.ids, vec![3, 4, 5, 7]);
        assert_eq!(changed.order[&7], 3);
        assert_eq!(changed.hunks[&0], GitInclusion::Partial);
        assert_eq!(changed.hunks[&1], GitInclusion::All);
    }

    #[test]
    fn 덩어리를_누르면_다_들었을_때만_뺀다() {
        let lines = sample();
        assert_eq!(hunk_toggle(&lines, Some(0)), Some((vec![3, 4, 5], true)));
        assert_eq!(hunk_toggle(&lines, Some(1)), Some((vec![7], false)));
        assert_eq!(hunk_toggle(&lines, Some(9)), None);
    }

    #[test]
    fn 끌기는_거꾸로도_사이_줄을_모두_고른다() {
        let ids = changed_lines(&sample()).ids;
        let down = Drag { include: true, from: 1, to: 2 };
        let up = Drag { include: false, from: 3, to: 1 };
        assert_eq!(down.picked(&ids), vec![4, 5]);
        assert_eq!(up.picked(&ids), vec![4, 5, 7]);
        assert_eq!(up.pending(Some(2)), Some(false));
        assert_eq!(up.pending(Some(0)), None);
        assert_eq!(up.pending(None), None);
    }

    #[test]
    fn 나란히_보기는_지운_줄과_더한_줄을_짝짓는다() {
        let lines = sample();
        let keys = |layout| diff_rows(&lines, layout).iter().map(DiffRow::key).collect::<Vec<_>>();
        assert_eq!(keys(DiffLayout::Unified), ["1", "2", "3", "4", "5", "6", "7"]);
        assert_eq!(keys(DiffLayout::Split), ["gap:1", "2", "3:4", "_:5", "gap:6", "_:7"]);
        let DiffRow::Pair { left, right, .. } = &diff_rows(&lines, DiffLayout::Split)[2] else { panic!("짝이어야 한다") };
        assert_eq!(left.as_ref().and_then(|line| line.included), Some(true));
        assert_eq!(right.as_ref().and_then(|line| line.included), Some(false));
    }

    #[test]
    fn 원본의_줄_고르기와_같은_줄을_보낸다() {
        let cases: Vec<Value> = serde_json::from_str(include_str!("../tests/golden/lines.json")).unwrap();
        for case in &cases {
            let mut lines: Vec<GitDiffLine> = serde_json::from_value(case["lines"].clone()).unwrap();
            let mut anchor = None;
            let mut version = 1;
            for entry in case["steps"].as_array().unwrap() {
                let step = entry["step"].as_array().unwrap();
                let id = step[1].as_i64().unwrap();
                let line = lines.iter().find(|line| line.id == id).unwrap().clone();
                let changed = changed_lines(&lines);
                let mut calls = Vec::new();
                match step[0].as_str().unwrap() {
                    "drag" => {
                        let mut drag = line.included.and_then(|included| changed.press(anchor, id, included, step[2] == true));
                        if let Some(to) = step.get(3).and_then(Value::as_i64).and_then(|to| changed.order.get(&to).copied()) {
                            drag = drag.map(|drag| Drag { to, ..drag });
                        }
                        let pending: Vec<Value> = lines
                            .iter()
                            .filter_map(|line| {
                                let pending = drag?.pending(changed.order.get(&line.id).copied())?;
                                Some(json!([line.id, pending]))
                            })
                            .collect();
                        assert_eq!(json!(pending), *step.last().unwrap(), "{entry}");
                        if let Some(drag) = drag {
                            anchor = Some(changed.ids[drag.to]);
                            calls.push((drag.picked(&changed.ids), Some(drag.include)));
                        }
                    }
                    "hunk" => {
                        let row = diff_rows(&lines, DiffLayout::Unified).into_iter().find(|row| row.key() == id.to_string()).unwrap();
                        let toggle = row.hunk().and_then(|hunk| hunk_toggle(&lines, Some(hunk)));
                        calls.extend(toggle.map(|(ids, include)| (ids, Some(include))));
                    }
                    "discardLine" => calls.extend(line.included.map(|_| (vec![id], None))),
                    _ => calls.extend(line.included.map(|_| (hunk_lines(&lines, line.hunk).map(|line| line.id).collect(), None))),
                }
                let sent: Vec<Value> = calls
                    .iter()
                    .map(|(ids, include)| match include {
                        Some(include) => json!(["include", ids, include, format!("v{version}")]),
                        None => json!(["discard", ids, format!("v{version}")]),
                    })
                    .collect();
                assert_eq!(json!(sent), entry["calls"], "{entry}");
                for (ids, include) in calls.into_iter().filter_map(|(ids, include)| Some((ids, include?))) {
                    version += 1;
                    lines.iter_mut().filter(|line| ids.contains(&line.id)).for_each(|line| line.included = Some(include));
                }
            }
            for (layout, name) in [(DiffLayout::Unified, "unified"), (DiffLayout::Split, "split")] {
                assert_eq!(drawn(&lines, layout), case[name], "{name}");
            }
        }
    }

    fn drawn(lines: &[GitDiffLine], layout: DiffLayout) -> Value {
        let changed = changed_lines(lines);
        let id = |line: &Option<GitDiffLine>| line.as_ref().map(|line| json!([line.id, null]));
        let rows = diff_rows(lines, layout).into_iter().map(|row| {
            let state = row.hunk().and_then(|hunk| changed.hunks.get(&hunk).copied());
            match &row {
                DiffRow::Gap { key, .. } => json!(["gap", key, state]),
                DiffRow::Line(line) => json!(["row", row.key(), json!(state).as_str().unwrap_or("idle"), [line.id, null]]),
                DiffRow::Pair { key, left, right } => json!(["row", key, json!(state).as_str().unwrap_or("idle"), id(left), id(right)]),
            }
        });
        rows.collect()
    }

    #[test]
    fn 큰_차이를_보이라는_말은_그_파일에만_든다() {
        assert_ne!(diff_target(&GitDiffSource::Working, "a"), diff_target(&GitDiffSource::Stash, "a"));
        assert_eq!(diff_target(&GitDiffSource::Working, "a"), "{\"kind\":\"working\"}\0a");
    }
}
