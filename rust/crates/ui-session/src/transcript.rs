use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use indexmap::IndexSet;
use shared_protocol::SessionHead;
use shared_session::{
    AttachedSnippet, ConversationItem, ConversationModel, LiveSessionPhase, TranscriptLayout, TranscriptRow, TurnProgress, display_items, turn_progress,
};
use ui_base::prelude::*;
use ui_kit::icons::{ChevronDown, ChevronUp, Sparkles, X};
use ui_kit::ui::{ChatDensity, ChatLayout, ChatLayoutScrollButton, EmptyState, Text, TextColor, TextType};
use ui_kit::{Button, ButtonVariant, IconButton, ScrollAlign, Size, TextField, Virtualizer, use_virtual_scroller};
use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, WheelEvent};

use crate::composer_state::composer_state;
use crate::items_store::Items;
use crate::mascot::SessionMascot;
use crate::session_image::use_image_session_provider;
use crate::transcript_rows::{Row, RowView, estimated_row_height};
use crate::transcript_scroll::{MeasuredRow, ScrollAnchor, ScrollBox, TranscriptScroll, follows_bottom, recall_scroll, remember_scroll, restored_top};

const COLUMN_PADDING: f64 = 24.0;
const ENTER_WINDOW: i64 = 600;
const GLIDE_FROM_VIEWPORT: f64 = 0.25;
const GLIDE_MS: f64 = 300.0;
const SCROLL_BUTTON_AFTER: f64 = 160.0;
const LIVE_FRAMES: usize = 6;
const OVERSCAN: usize = 6;

fn glide_ease(t: f64) -> f64 {
    1.0 - (1.0 - t).powi(3)
}

fn reduced_motion() -> bool {
    window().match_media("(prefers-reduced-motion: reduce)").ok().flatten().is_some_and(|query| query.matches())
}

pub(crate) struct Sheet {
    items: Items,
    expanded: Rc<IndexSet<String>>,
    working: bool,
    rows: Vec<Rc<Row>>,
}

fn laid(items: &[Rc<ConversationItem>], expanded: &IndexSet<String>, working: bool) -> Vec<TranscriptRow> {
    let shown = display_items(&ConversationModel { items: items.to_vec(), ..ConversationModel::default() });
    TranscriptLayout::rows(&shown, expanded, working)
}

fn is_self_contained(items: &[Rc<ConversationItem>]) -> bool {
    let mut parents = items.iter().filter_map(|item| item.parent_tool_use_id.as_deref()).peekable();
    if parents.peek().is_none() {
        return true;
    }
    let ids: HashSet<&str> = items.iter().map(|item| item.id.as_str()).collect();
    parents.all(|parent| ids.contains(parent))
}

impl Sheet {
    pub(crate) fn new(items: Items, expanded: Rc<IndexSet<String>>, working: bool) -> Self {
        let mut rows: Vec<Rc<Row>> = laid(&items, &expanded, working).into_iter().map(|row| Rc::new(Row::Laid(row))).collect();
        rows.extend(working.then(|| Rc::new(Row::Working)));
        Sheet { items, expanded, working, rows }
    }

    pub(crate) fn rows(&self) -> &[Rc<Row>] {
        &self.rows
    }

    fn settled(&self, items: &Items) -> Option<(usize, usize)> {
        let same = self.items.iter().zip(items.iter()).take_while(|(old, new)| Rc::ptr_eq(old, new)).count();
        let turn = items[..same].iter().rposition(|item| item.is_user() && item.parent_tool_use_id.is_none())?;
        let whole = [&items[..turn], &items[turn..], &self.items[turn..]].into_iter().all(is_self_contained);
        let first = self.rows.iter().rposition(|row| row.item().is_some_and(|item| Rc::ptr_eq(item, &items[turn])))?;
        whole.then_some((turn, first))
    }

    pub(crate) fn update(&mut self, items: Items, expanded: Rc<IndexSet<String>>, working: bool) -> Option<usize> {
        if Rc::ptr_eq(&self.items, &items) && self.expanded == expanded && self.working == working {
            return None;
        }
        let (turn, first) = if self.expanded == expanded { self.settled(&items).unwrap_or_default() } else { (0, 0) };
        let old = self.rows.split_off(first);
        let mut next: Vec<Row> = laid(&items[turn..], &expanded, working).into_iter().map(Row::Laid).collect();
        next.extend(working.then_some(Row::Working));
        let same = old.iter().zip(&next).take_while(|(old, new)| ***old == **new).count();
        let is_same = same == old.len() && same == next.len();
        self.rows.extend(next.into_iter().enumerate().map(|(index, row)| match old.get(index) {
            Some(known) if **known == row => known.clone(),
            _ => Rc::new(row),
        }));
        (self.items, self.expanded, self.working) = (items, expanded, working);
        (!is_same).then_some(first + same)
    }
}

type ItemHandler = Option<Callback<Rc<ConversationItem>>>;

#[derive(Props, Clone)]
pub struct TranscriptProps {
    pub head: Rc<SessionHead>,
    pub items: Items,
    pub loaded: bool,
    pub place: Option<String>,
    pub on_quote: Option<Callback<AttachedSnippet>>,
    #[props(default)]
    pub on_rewind: ItemHandler,
    #[props(default)]
    pub on_edit: ItemHandler,
    #[props(default)]
    pub on_fork: ItemHandler,
    pub active: bool,
    #[props(default)]
    pub findable: bool,
    pub image_session_id: Option<String>,
    pub scroll_key: Option<String>,
    pub dock: Option<Element>,
    #[props(default)]
    pub ended: bool,
}

impl PartialEq for TranscriptProps {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.head, &other.head)
            && Rc::ptr_eq(&self.items, &other.items)
            && self.loaded == other.loaded
            && self.place == other.place
            && self.on_quote == other.on_quote
            && self.on_rewind == other.on_rewind
            && self.on_edit == other.on_edit
            && self.on_fork == other.on_fork
            && self.active == other.active
            && self.findable == other.findable
            && self.image_session_id == other.image_session_id
            && self.scroll_key == other.scroll_key
            && self.dock == other.dock
            && self.ended == other.ended
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Find {
    query: String,
    human_only: bool,
    cursor: usize,
}

struct Opening {
    pinned: bool,
    top: f64,
    measured: Vec<MeasuredRow>,
}

fn put(mut signal: Signal<bool>, value: bool) {
    if *signal.peek() != value {
        signal.set(value);
    }
}

#[derive(Clone)]
struct Follow {
    scroller: ElementRef,
    pinned: Rc<Cell<bool>>,
    gliding: Rc<Cell<Option<Frame>>>,
    away: Signal<bool>,
    unread: Signal<bool>,
}

impl Follow {
    fn is_held(&self) -> bool {
        self.pinned.get() && self.gliding.get().is_none()
    }

    fn jump(&self, element: &HtmlElement) {
        element.set_scroll_y(f64::from(element.scroll_height()));
    }

    fn stop(&self) {
        if let Some(frame) = self.gliding.take() {
            frame.cancel();
        }
    }

    fn glide(&self, element: HtmlElement) {
        if reduced_motion() {
            self.jump(&element);
            return;
        }
        self.stop();
        let start = window().performance().map_or(0.0, |clock| clock.now());
        let from = element.scroll_y();
        self.glide_step(element, from, start);
    }

    fn glide_step(&self, element: HtmlElement, from: f64, start: f64) {
        let follow = self.clone();
        self.gliding.set(Some(frame_at(move |time| {
            follow.gliding.set(None);
            if !follow.pinned.get() {
                return;
            }
            let progress = ((time - start) / GLIDE_MS).min(1.0);
            let bottom = f64::from(element.scroll_height() - element.client_height());
            element.set_scroll_y(from + (bottom - from) * glide_ease(progress));
            if progress < 1.0 {
                follow.glide_step(element, from, start);
            }
        })));
    }

    fn to_bottom(&self) {
        let Some(element) = self.scroller.get() else { return };
        self.pinned.set(true);
        put(self.away, false);
        put(self.unread, false);
        self.glide(element);
    }

    fn scrolled(&self, element: &HtmlElement, before: &Cell<f64>) {
        let top = element.scroll_y();
        let previous = before.replace(top);
        if self.gliding.get().is_some() {
            return;
        }
        let seen = ScrollBox { top, height: f64::from(element.scroll_height()), viewport: f64::from(element.client_height()) };
        self.pinned.set(follows_bottom(self.pinned.get(), previous, seen));
        put(self.away, !self.pinned.get() && seen.height - top - seen.viewport > SCROLL_BUTTON_AFTER);
        if self.pinned.get() {
            put(self.unread, false);
        }
    }

    fn taken_over(&self, event: &web_sys::Event) {
        let wheel = event.dyn_ref::<WheelEvent>();
        if self.gliding.get().is_none() || wheel.is_some_and(|wheel| wheel.delta_y() >= 0.0) {
            return;
        }
        if event.target_element().is_some_and(|target| target.closest("[data-chat-scroll-button]").is_ok_and(|button| button.is_some())) {
            return;
        }
        self.stop();
        if wheel.is_some() {
            self.pinned.set(false);
        }
    }

    fn watch(self, dock: ElementRef) -> Option<impl FnOnce()> {
        let element = self.scroller.get()?;
        let passive = ListenerOptions { capture: false, passive: Some(true) };
        let before = Rc::new(Cell::new(element.scroll_y()));
        let scroll = listen(&element, "scroll", passive, {
            let (follow, element) = (self.clone(), element.clone());
            move |_| follow.scrolled(&element, &before)
        });
        let taken = [("wheel", passive), ("pointerdown", ListenerOptions::default())].map(|(event, options)| {
            let follow = self.clone();
            listen(&element, event, options, move |event| follow.taken_over(&event))
        });
        let viewport = watch_resize(&[&element], {
            let (follow, element) = (self.clone(), element.clone());
            move || {
                if follow.is_held() {
                    follow.jump(&element);
                }
            }
        });
        let docked = dock.get().and_then(|dock| {
            let (follow, watched) = (self.clone(), dock.clone());
            let height = Cell::new(dock.offset_height());
            watch_resize(&[&dock], move || {
                let next = watched.offset_height();
                if height.replace(next) != next && follow.is_held() {
                    follow.jump(&element);
                }
            })
        });
        Some(move || {
            self.stop();
            drop((scroll, taken, viewport, docked));
        })
    }
}

fn use_expand_all(session_id: Option<String>) -> bool {
    let read = |session_id: &Option<String>| session_id.as_deref().is_some_and(|id| composer_state(id).snapshot().expand_all);
    let expanded = use_signal(|| read(&session_id));
    use_layout(session_id.clone(), move || {
        put(expanded, read(&session_id));
        let scope = ScopeHandle::current();
        session_id.clone().map(|id| composer_state(&id).subscribe(move || scope.run(|| put(expanded, read(&session_id)))))
    });
    expanded()
}

#[component]
pub fn Transcript(props: TranscriptProps) -> Element {
    let TranscriptProps { head, items, loaded, place, on_quote, on_rewind, on_edit, on_fork, active, findable, image_session_id, scroll_key, dock, ended } =
        props;
    use_image_session_provider(image_session_id.clone());
    let expand_all = use_expand_all(image_session_id);
    let mut toggled_tools = use_signal(HashSet::<String>::new);
    let mut expanded_groups = use_signal(|| Rc::new(IndexSet::<String>::new()));

    let working = head.phase == LiveSessionPhase::Working;
    let started_at = head.status.turn_started_at;
    let expanded = expanded_groups.read().clone();
    let is_first = use_hook(|| Rc::new(Cell::new(true))).replace(false);
    let sheet = use_hook(|| Rc::new(RefCell::new(Sheet::new(items.clone(), expanded.clone(), working))));
    let changed = if is_first { Some(0) } else { sheet.borrow_mut().update(items.clone(), expanded.clone(), working) };
    let counted = use_hook(|| Rc::new(RefCell::new(None::<(Items, Option<i64>, TurnProgress)>)));
    let progress = working.then(|| {
        let mut counted = counted.borrow_mut();
        match &*counted {
            Some((of, at, progress)) if Rc::ptr_eq(of, &items) && *at == started_at => *progress,
            _ => {
                let progress = turn_progress(&items, started_at);
                *counted = Some((items.clone(), started_at, progress));
                progress
            }
        }
    });

    let on_toggle_tool = use_callback(move |id: String| {
        let mut toggled = toggled_tools.write();
        if !toggled.remove(&id) {
            toggled.insert(id);
        }
    });
    let on_toggle_group = use_callback(move |id: String| {
        let mut held = expanded_groups.write();
        let expanded = Rc::make_mut(&mut held);
        if !expanded.shift_remove(&id) {
            expanded.insert(id);
        }
    });

    let mut find = use_signal(|| None::<Find>);
    let finding = find();
    let found = use_hook(|| Rc::new(RefCell::new((String::new(), false, Rc::new(Vec::<usize>::new())))));
    let hits: Rc<Vec<usize>> = match &finding {
        None => Rc::default(),
        Some(find) => {
            let mut found = found.borrow_mut();
            if changed.is_some() || (found.0.as_str(), found.1) != (find.query.as_str(), find.human_only) {
                let rows: Vec<TranscriptRow> =
                    sheet.borrow().rows().iter().filter_map(|row| if let Row::Laid(row) = &**row { Some(row.clone()) } else { None }).collect();
                *found = (find.query.clone(), find.human_only, Rc::new(TranscriptLayout::find_rows(&rows, &find.query, find.human_only)));
            }
            found.2.clone()
        }
    };
    let cursor = finding.as_ref().map(|find| find.cursor);
    let hit_row = cursor.filter(|_| !hits.is_empty()).map(|cursor| hits[cursor.min(hits.len() - 1)]);
    let pane_focused = use_pane_focused();
    use_listener_when(active && findable && pane_focused, Target::Window, "keydown", ListenerOptions::default(), move |event| {
        let Some(event) = event.dyn_ref::<web_sys::KeyboardEvent>() else { return };
        if event.key().to_lowercase() != "f" || !event.meta_key() || event.shift_key() || event.alt_key() || event.ctrl_key() {
            return;
        }
        event.prevent_default();
        if find.peek().is_none() {
            find.set(Some(Find::default()));
        }
    });

    let opening = use_hook(|| {
        let Some(left) = scroll_key.as_deref().and_then(recall_scroll) else { return Rc::new(Opening { pinned: true, top: 0.0, measured: Vec::new() }) };
        let sheet = sheet.borrow();
        let rows = sheet.rows();
        let top = if left.pinned {
            0.0
        } else {
            restored_top(&left, rows.len(), |index| rows[index].key(), |index| estimated_row_height(&rows[index]), COLUMN_PADDING)
        };
        Rc::new(Opening { pinned: left.pinned, top, measured: left.measured })
    });
    let (scroller, dock_box) = (use_element(), use_element());
    let away = use_signal(|| !opening.pinned);
    let unread = use_signal(|| false);
    let follow = use_hook(|| Follow { scroller, pinned: Rc::new(Cell::new(opening.pinned)), gliding: Rc::default(), away, unread });

    let list =
        use_virtual_scroller(scroller, || Virtualizer::starting(COLUMN_PADDING, opening.top, opening.measured.iter().map(|row| (row.key.clone(), row.size))));
    if let Some(from) = changed {
        let sheet = sheet.borrow();
        let rows = sheet.rows();
        let frames = rows.iter().enumerate().rev().filter(|(_, row)| row.is_live_frame()).map(|(index, _)| index).take(LIVE_FRAMES).collect();
        list.rows(|core| {
            core.splice_rows(from, rows[from..].iter().map(|row| row.key()), rows[from..].iter().map(|row| estimated_row_height(row)), OVERSCAN);
            core.keep(frames);
        });
    }
    let (total, placed) = list.rows(|core| (core.total(), core.placed()));
    let count = sheet.borrow().rows().len();

    use_mount({
        let follow = follow.clone();
        move || follow.watch(dock_box)
    });
    use_layout(scroll_key.clone(), {
        let (follow, list) = (follow.clone(), list.clone());
        move || {
            move || {
                let Some(key) = scroll_key else { return };
                let shown = follow.scroller.get().map(|element| element.scroll_y());
                let scroll = list.rows(|core| {
                    let top = shown.unwrap_or(core.offset());
                    let anchor = core.row_at(top).map(|(key, start)| ScrollAnchor { key: key.to_owned(), offset: top - start });
                    let measured = core.measured().map(|(key, size)| MeasuredRow { key: key.to_owned(), size }).collect();
                    TranscriptScroll { pinned: follow.pinned.get(), top, anchor, measured }
                });
                remember_scroll(&key, scroll);
            }
        }
    });

    let settled_on = use_hook(|| Rc::new(Cell::new(None::<(bool, bool, usize)>)));
    use_layout((total, count, active, loaded), {
        let follow = follow.clone();
        move || {
            let last = settled_on.replace(Some((active, loaded, count)));
            let arrived = last.is_some_and(|last| (last.0, last.1) == (active, loaded) && count > last.2);
            if !follow.pinned.get() && arrived {
                put(follow.unread, true);
            }
            let Some(element) = follow.scroller.get().filter(|_| follow.is_held()) else { return };
            let viewport = f64::from(element.client_height());
            let gap = f64::from(element.scroll_height()) - viewport - element.scroll_y();
            if !arrived || !active || gap <= viewport * GLIDE_FROM_VIEWPORT || reduced_motion() {
                follow.jump(&element);
            } else {
                follow.glide(element);
            }
        }
    });
    use_layout((hit_row, cursor), {
        let (follow, list) = (follow.clone(), list.clone());
        move || {
            if let Some(hit) = hit_row {
                follow.pinned.set(false);
                list.scroll_to_index(hit, ScrollAlign::Center);
            }
        }
    });

    let first_seen = use_hook(|| Rc::new(RefCell::new(None::<HashMap<String, i64>>)));
    if loaded && first_seen.borrow().is_none() {
        first_seen.replace(Some(sheet.borrow().rows().iter().map(|row| (row.key(), 0)).collect()));
    }
    let now = jskit::time::now_ms();
    let entering = |key: &str| {
        first_seen.borrow_mut().as_mut().is_some_and(|seen| match seen.get(key) {
            Some(at) => now - at < ENTER_WINDOW,
            None => seen.insert(key.to_owned(), now).is_none(),
        })
    };

    let toggled = toggled_tools.read();
    let sheet = sheet.borrow();
    let rows = sheet.rows();
    let enter_motion = |index: usize, key: &str| {
        if !entering(key) {
            return None;
        }
        if rows[index].is_from_user() {
            return Some("user");
        }
        let answers = index > 0 && rows[index - 1].is_from_user();
        (working && answers && !matches!(*rows[index], Row::Working)).then_some("reply")
    };
    let placed = placed.into_iter().filter(|place| place.index < rows.len());
    let drawn = with_keys(placed, |place| rows[place.index].key()).into_iter().map(|(key, place)| {
        let row = rows[place.index].clone();
        let (index, list) = (place.index, list.clone());
        let is_working = matches!(*row, Row::Working);
        let toggled = match &*row {
            Row::Laid(TranscriptRow::ToolGroup { group }) => expanded.contains(&group.id),
            Row::Laid(TranscriptRow::Item { item, .. }) => item.call().is_some_and(|call| toggled.contains(&call.tool_use_id)),
            _ => false,
        };
        rsx! {
            div {
                key: "{key}", "data-index": "{index}", onmounted: move |event| list.mounted(&event), class: "ss-row",
                "data-enter": enter_motion(index, &key), "data-hit": (hit_row == Some(index)).then_some("true"),
                style: "top:{place.start - COLUMN_PADDING}px;isolation:isolate",
                RowView {
                    row, started_at: started_at.filter(|_| is_working), active, turn_active: is_working && working, progress: progress.filter(|_| is_working),
                    expand_all, toggled, on_toggle_tool, on_toggle_group, on_quote, on_rewind, on_fork, on_edit, cwd: head.status.cwd.clone(),
                }
            }
        }
    });
    let bottom = if dock.is_some() { 0.0 } else { COLUMN_PADDING };
    let list = rsx! {
        div { class: "readable", style: "padding-top:{COLUMN_PADDING}px;padding-bottom:{bottom}px", hidden: rows.is_empty(),
            div { style: "height:{total}px;position:relative;width:100%", {drawn} }
        }
    };
    let empty = rows.is_empty() && loaded;
    let find_bar = finding.map(|value| rsx! { FindBar { find: value, count: hits.len(), on_change: move |next| find.set(next) } });
    let label = unread().then(|| t!("New messages"));
    let scroll_button = rsx! { ChatLayoutScrollButton { is_visible: away(), label, on_click: move |()| follow.to_bottom() } };

    let Some(dock) = dock else {
        return rsx! {
            div { onmounted: scroller.mount(), class: "scroll ss-transcript",
                {find_bar}
                if empty {
                    EmptyState {
                        class: "ss-empty-hint", icon: rsx! { Sparkles { size: 24.0 } }, title: rsx! { {t!("How can I help?")} },
                        description: place.map(|place| rsx! { "{place}" }),
                    }
                }
                {list}
                div { class: "ss-scroll-float", {scroll_button} }
            }
        };
    };
    rsx! {
        ChatLayout {
            reference: scroller, density: ChatDensity::Compact, class: "scroll ss-transcript", "data-landing": empty.then_some(""), scroll_button,
            empty_state: rsx! { Landing { place, ended, active } },
            composer: rsx! { div { onmounted: dock_box.mount(), class: "ss-dock-column", {dock} } },
            if !empty {
                {find_bar}
                {list}
            }
        }
    }
}

#[component]
fn Landing(place: Option<String>, ended: bool, active: bool) -> Element {
    rsx! {
        div { class: "ss-landing",
            SessionMascot { active }
            div { class: "ss-landing-where",
                Text { r#type: TextType::Large, r#as: "h2", max_lines: 1, {place.unwrap_or_else(|| t!("New session"))} }
            }
            Text { r#type: TextType::Display2, r#as: "h1", {if ended { t!("No conversation.") } else { t!("How can I help?") }} }
        }
    }
}

#[component]
fn FindBar(find: Find, count: usize, on_change: EventHandler<Option<Find>>) -> Element {
    let at = find.cursor.min(count.saturating_sub(1));
    let position = if count == 0 { "0".to_owned() } else { format!("{} / {count}", at + 1) };
    let step = {
        let find = find.clone();
        use_callback(move |by: usize| {
            if count > 0 {
                on_change.call(Some(Find { cursor: (at + by) % count, ..find.clone() }));
            }
        })
    };
    let back = count.saturating_sub(1);
    let (typed, narrowed) = (find.clone(), find.clone());
    rsx! {
        div { class: "ss-find-anchor",
            div { class: "ss-find", role: "search",
                div { class: "ss-find-field",
                    TextField {
                        size: Size::Sm, auto_focus: true, value: find.query, placeholder: t!("Find in conversation"),
                        on_change: move |query| on_change.call(Some(Find { query, cursor: 0, ..typed.clone() })),
                        on_key_down: move |event: KeyboardEvent| {
                            if event.is_composing() {
                                return;
                            }
                            match event.key() {
                                Key::Enter => {
                                    event.prevent_default();
                                    step.call(if event.modifiers().shift() { back } else { 1 });
                                }
                                Key::Escape => {
                                    event.prevent_default();
                                    on_change.call(None);
                                }
                                _ => {}
                            }
                        },
                    }
                }
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, class: "ss-find-count", "{position}" }
                Button {
                    variant: ButtonVariant::Ghost, size: Size::Sm, aria_pressed: find.human_only,
                    on_click: move |_| on_change.call(Some(Find { human_only: !narrowed.human_only, cursor: 0, ..narrowed.clone() })),
                    {t!("My messages only")}
                }
                IconButton { label: t!("Previous"), disabled: count == 0, on_click: move |_| step.call(back), ChevronUp { size: 16.0 } }
                IconButton { label: t!("Next"), disabled: count == 0, on_click: move |_| step.call(1), ChevronDown { size: 16.0 } }
                IconButton { label: t!("Close"), on_click: move |_| on_change.call(None), X { size: 16.0 } }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use shared_session::{ConversationContent, Notice, NoticeKind, new_conversation_item};

    use super::*;

    fn user(id: &str) -> Rc<ConversationItem> {
        Rc::new(new_conversation_item(id.to_owned(), ConversationContent::User { text: id.to_owned() }))
    }

    fn answer(id: &str, text: &str) -> Rc<ConversationItem> {
        Rc::new(new_conversation_item(id.to_owned(), ConversationContent::Assistant { text: text.to_owned(), is_streaming: false }))
    }

    fn thought(id: &str, parent: Option<&str>) -> Rc<ConversationItem> {
        let mut item = new_conversation_item(id.to_owned(), ConversationContent::Thinking { text: id.to_owned(), is_streaming: false });
        item.parent_tool_use_id = parent.map(str::to_owned);
        Rc::new(item)
    }

    fn stats(id: &str) -> Rc<ConversationItem> {
        Rc::new(new_conversation_item(id.to_owned(), ConversationContent::Notice { notice: Notice { kind: NoticeKind::TurnStats, text: id.to_owned() } }))
    }

    fn keys(sheet: &Sheet) -> Vec<String> {
        sheet.rows().iter().map(|row| row.key()).collect()
    }

    fn check(steps: &[(Vec<Rc<ConversationItem>>, bool)]) -> Vec<Option<usize>> {
        let expanded = Rc::new(IndexSet::new());
        let mut sheet = Sheet::new(Rc::new(steps[0].0.clone()), expanded.clone(), steps[0].1);
        steps[1..]
            .iter()
            .map(|(items, working)| {
                let items: Items = Rc::new(items.clone());
                let before = sheet.rows().to_vec();
                let changed = sheet.update(items.clone(), expanded.clone(), *working);
                let whole = Sheet::new(items, expanded.clone(), *working);
                assert_eq!(keys(&sheet), keys(&whole));
                assert!(sheet.rows().iter().zip(whole.rows()).all(|(kept, laid)| **kept == **laid));
                let kept = changed.unwrap_or(before.len());
                assert!(before[..kept].iter().zip(sheet.rows()).all(|(before, after)| Rc::ptr_eq(before, after)));
                changed
            })
            .collect()
    }

    #[test]
    fn 바뀐_차례만_다시_펼쳐도_전체를_펼친_것과_같다() {
        let old = [user("u1"), thought("t1", None), thought("t2", None), answer("a1", "하나"), stats("s1"), user("u2")];
        let with = |tail: &[Rc<ConversationItem>]| old.iter().chain(tail).cloned().collect::<Vec<_>>();
        let think = thought("t3", None);
        let steps = [
            (with(&[]), true),
            (with(std::slice::from_ref(&think)), true),
            (with(&[think.clone(), answer("a2", "둘")]), true),
            (with(&[think.clone(), answer("a2", "둘 셋")]), true),
            (with(&[think.clone(), answer("a2", "둘 셋")]), false),
            (old[..3].to_vec(), false),
        ];
        assert_eq!(check(&steps), [Some(6), Some(7), Some(7), Some(7), Some(3)]);
    }

    #[test]
    fn 앞_차례에_딸린_항목이_오면_처음부터_다시_펼친다() {
        let (first, second, reply) = (user("u1"), user("u2"), answer("a1", "하나"));
        let base = vec![first.clone(), reply.clone(), second.clone()];
        let nested = [base.clone(), vec![thought("t1", Some("a1"))]].concat();
        check(&[(base.clone(), true), (nested.clone(), true), (base, true), (nested, false)]);
    }
}
