use std::collections::{HashMap, HashSet};

use shared_content::wiki::{
    WIKI_HREF_PREFIX, WikiHistory, ancestor_directories, can_go_back, can_go_forward, go_back, go_forward, new_wiki_history, open_page,
};
use shared_protocol::{Intent, Topic};
use shared_protocol::{NoArgs, WikiLinkResolution, WikiResolveLinkArgs, WikiStateValue, intents, topics};
use ui_base::prelude::*;
use ui_kit::ui::{Text, TextColor, ToastOptions, use_toast};
use ui_kit::{Button, ButtonVariant, DetailColumn, Dialog, HistoryDirection, ListDetail};
use wasm_bindgen::JsCast;
use web_sys::KeyboardEvent as NativeKeyboardEvent;

use crate::document::WikiDocument;
use crate::fixture_route::wiki_fixture_requested;
use crate::graph::WikiGraph;
use crate::sidebar::WikiSidebar;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ViewKey {
    Travel(HistoryDirection),
    Find,
}

fn view_key(key: &str) -> Option<ViewKey> {
    match key {
        "[" => Some(ViewKey::Travel(HistoryDirection::Back)),
        "]" => Some(ViewKey::Travel(HistoryDirection::Forward)),
        "f" | "F" => Some(ViewKey::Find),
        _ => None,
    }
}

fn travel_target(history: &WikiHistory, direction: HistoryDirection) -> Option<&String> {
    match direction {
        HistoryDirection::Back => history.back.last(),
        HistoryDirection::Forward => history.forward.last(),
    }
}

fn expand_all(expanded: &mut Signal<HashSet<String>>, page_id: &str) {
    let missing: Vec<String> = ancestor_directories(page_id).into_iter().filter(|path| !expanded.peek().contains(path)).collect();
    if !missing.is_empty() {
        expanded.write().extend(missing);
    }
}

pub(crate) fn open_file(path: String) {
    if let Some(shell) = shell::bridge() {
        spawn(async move {
            let _ = shell.open_path(&path).await;
        });
    }
}

#[component]
pub fn WikiView(active: bool) -> Element {
    let core = use_core();
    let intents = core.intents();
    let state = use_topic::<WikiStateValue>(topics::Wiki::NAME);
    let mut nav = use_signal(new_wiki_history);
    let mut expanded = use_signal(|| HashSet::from(["wiki".to_owned()]));
    let mut pending_fragment = use_signal(|| None::<String>);
    let mut reading = use_signal(|| false);
    let mut showing_graph = use_signal(|| false);
    let mut graph_visited = use_signal(|| false);
    let mut pending_open = use_signal(|| None::<String>);
    let mut positions = use_hook(|| CopyValue::new(HashMap::<String, f64>::new()));
    let mut pending_scroll = use_signal(|| None::<f64>);
    let mut find_request = use_signal(|| 0_u32);

    let open = use_callback(move |(page_id, fragment): (String, Option<String>)| {
        open_page(&mut nav.write(), &page_id);
        pending_fragment.set(fragment);
        pending_scroll.set(None);
        reading.set(true);
    });
    let open_only = use_callback(move |page_id: String| open.call((page_id, None)));
    let leave = use_callback(move |()| {
        showing_graph.set(false);
        reading.set(false);
    });
    let history = use_callback(move |direction: HistoryDirection| {
        let Some(target) = travel_target(&nav.peek(), direction).cloned() else {
            if direction == HistoryDirection::Back {
                leave.call(());
            }
            return;
        };
        match direction {
            HistoryDirection::Back => go_back(&mut nav.write()),
            HistoryDirection::Forward => go_forward(&mut nav.write()),
        }
        pending_fragment.set(None);
        pending_scroll.set(positions.peek().get(&target).copied());
    });
    let show_graph = use_callback(move |()| {
        showing_graph.set(true);
        graph_visited.set(true);
    });
    let hide_graph = use_callback(move |()| showing_graph.set(false));
    let refresh = use_callback(move |()| {
        spawn(async move {
            let _ = intents.call::<Value>(intents::WikiRefresh::NAME, NoArgs).await;
        });
    });

    use_mount(move || {
        if wiki_fixture_requested()
            && let Some(client) = core.daemon_client()
        {
            let scene = crate::dev_fixture::install(&client);
            if let Some(page) = scene.page {
                open_only.call(page.to_owned());
            }
            if scene.graph {
                after(0, move || show_graph.call(()));
            }
        }
        refresh.call(());
    });

    let focus = use_nav_focus("wiki");
    use_layout(focus.clone(), move || {
        if let Some(page_id) = focus.get("pageID") {
            open_only.call(page_id.to_owned());
            hide_graph.call(());
            focus.consume();
        }
    });

    let current = nav.read().current.clone();
    use_layout(current.clone(), {
        let current = current.clone();
        move || {
            hide_graph.call(());
            if let Some(current) = current {
                expand_all(&mut expanded, &current);
            }
        }
    });

    let toast = use_toast();
    let show_broken_link = move |message: String| {
        let mut options = ToastOptions::new(message);
        options.unique_id = Some("wiki.broken-link".to_owned());
        options.auto_hide_duration = 3000;
        toast(options);
    };
    let follow = use_callback(move |(href, from_frame): (String, bool)| {
        let Some(from) = nav.peek().current.clone() else { return };
        spawn(async move {
            match intents.call::<WikiLinkResolution>(intents::WikiResolveLink::NAME, WikiResolveLinkArgs { from, href }).await {
                Ok(WikiLinkResolution::Page { id, fragment }) => open.call((id, fragment)),
                Ok(WikiLinkResolution::Reveal { path }) => {
                    if let Some(shell) = shell::bridge() {
                        let _ = shell.reveal_path(&path);
                    }
                }
                Ok(WikiLinkResolution::Open { path }) if from_frame => pending_open.set(Some(path)),
                Ok(WikiLinkResolution::Open { path }) => open_file(path),
                Ok(WikiLinkResolution::Broken { message }) => show_broken_link(message),
                Ok(WikiLinkResolution::External) => {}
                Err(error) => show_broken_link(error_message(error)),
            }
        });
    });
    let on_link = use_callback(move |href: String| {
        let ours = href.starts_with(WIKI_HREF_PREFIX) && nav.peek().current.is_some();
        if ours {
            follow.call((href, false));
        }
        ours
    });
    let on_frame_link = use_callback(move |href: String| follow.call((href, true)));
    let answer_open = use_callback(move |confirmed: bool| {
        let path = pending_open.take();
        if let Some(path) = path.filter(|_| confirmed) {
            open_file(path);
        }
    });

    let pane_focused = use_pane_focused();
    use_listener_when(active && pane_focused, Target::Window, "keydown", ListenerOptions::default(), move |event| {
        let Some(event) = event.dyn_ref::<NativeKeyboardEvent>() else { return };
        if !event.meta_key() || event.shift_key() || event.alt_key() || event.ctrl_key() || event.is_composing() {
            return;
        }
        match view_key(&event.key()) {
            Some(ViewKey::Travel(direction)) => history.call(direction),
            Some(ViewKey::Find) => find_request += 1,
            None => return,
        }
        event.prevent_default();
    });

    let on_folder = use_callback(move |(rel_path, open): (String, bool)| {
        if expanded.peek().contains(&rel_path) == open {
            return;
        }
        let mut expanded = expanded.write();
        if open {
            expanded.insert(rel_path);
        } else {
            expanded.remove(&rel_path);
        }
    });
    let reveal_folder = use_callback(move |rel_path: String| {
        expand_all(&mut expanded, &format!("{rel_path}/_"));
        leave.call(());
    });
    let graph_open = use_callback(move |page_id: String| {
        open_only.call(page_id);
        hide_graph.call(());
    });
    let consume_fragment = use_callback(move |()| pending_fragment.set(None));
    let consume_scroll = use_callback(move |()| pending_scroll.set(None));
    let remember_scroll = use_callback(move |(page_id, y): (String, f64)| {
        positions.write().insert(page_id, y);
    });

    let (available, revision) = state.read().as_ref().map_or((true, 0), |state| (state.available, state.revision));
    let graph = showing_graph();
    let returnable = reading() && current.is_some();
    let shown = available && (graph || returnable);
    rsx! {
        ListDetail { open: shown, on_back: leave, back_label: t!("Wiki"), back_key: false,
            rest: rsx! {
                Dialog {
                    open: pending_open.read().is_some(),
                    on_close: move |()| answer_open.call(false),
                    title: t!("Open this file?"),
                    actions: rsx! {
                        Button { on_click: move |_| answer_open.call(false), {t!("Cancel")} }
                        Button { variant: ButtonVariant::Primary, on_click: move |_| answer_open.call(true), {t!("Open in default app")} }
                    },
                    Text { color: TextColor::Secondary,
                        {t!("The document wants to open this file in its default app. Make sure it isn't an executable.")}
                    }
                    div { class: "wiki-open-path selectable", {pending_open()} }
                }
            },
            WikiSidebar { state, current: current.clone(), expanded, on_folder, on_open: open_only, on_graph: show_graph, on_refresh: refresh }
            DetailColumn { class: "wiki-stage", bar: rsx! {},
                div { class: "wiki-layer", "data-shown": "{!graph}", "inert": graph.then_some(""),
                    if let Some(page_id) = current.clone().filter(|_| available) {
                        WikiDocument {
                            page_id,
                            revision,
                            can_go_back: can_go_back(&nav.read()),
                            can_go_forward: can_go_forward(&nav.read()),
                            on_history: history,
                            pending_fragment: pending_fragment(),
                            on_fragment_consumed: consume_fragment,
                            pending_scroll: pending_scroll(),
                            on_scroll_consumed: consume_scroll,
                            on_scroll_position: remember_scroll,
                            find_request: find_request(),
                            on_open: open_only,
                            on_link,
                            on_frame_link,
                            on_reveal_folder: reveal_folder,
                        }
                    }
                }
                if graph_visited() && available {
                    div { class: "wiki-layer", "data-shown": "{graph}", "inert": (!graph).then_some(""), "aria-hidden": "{!graph}",
                        WikiGraph { shown: active && graph, revision, current, on_open: graph_open, on_close: returnable.then_some(hide_graph) }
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
    fn 단축키는_이동과_찾기만_받는다() {
        assert_eq!(view_key("["), Some(ViewKey::Travel(HistoryDirection::Back)));
        assert_eq!(view_key("]"), Some(ViewKey::Travel(HistoryDirection::Forward)));
        assert_eq!(view_key("f"), Some(ViewKey::Find));
        assert_eq!(view_key("F"), Some(ViewKey::Find));
        assert_eq!(view_key("ㄹ"), None);
    }

    #[test]
    fn 이동할_쪽은_기록의_끝에서_고른다() {
        let mut history = new_wiki_history();
        assert_eq!(travel_target(&history, HistoryDirection::Back), None);
        for page in ["a.md", "b.md", "c.md"] {
            open_page(&mut history, page);
        }
        go_back(&mut history);
        assert_eq!(travel_target(&history, HistoryDirection::Back).map(String::as_str), Some("a.md"));
        assert_eq!(travel_target(&history, HistoryDirection::Forward).map(String::as_str), Some("c.md"));
    }
}
