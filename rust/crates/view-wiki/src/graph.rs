use std::rc::Rc;

use serde::Serialize;
use shared_content::wiki::{WikiGraphSettings, parse_wiki_graph_settings};
use shared_protocol::{Intent, WikiGraphArgs, WikiGraphValue, intents};
use ui_base::prelude::*;
use ui_kit::ui::{Text, TextColor, TextType, TextWeight, Toolbar, ToolbarSize};
use ui_kit::{BackButton, Empty, IconButton, Spinner, icons};
use wasm_bindgen::JsCast;
use web_sys::{FocusOptions, HtmlCanvasElement};

use crate::graph_controls::{DEFAULT_GRAPH_PANEL, GraphChange, GraphControls, GraphPanelState, GraphSections};
use crate::graph_renderer::GraphRenderer;
use crate::graph_scene::GraphKey;
use crate::use_debounced::use_debounced;

const STORAGE_KEY: &str = "soguem.wiki.graph";
const SEARCH_DELAY_MS: u32 = 250;
const GRAPH_KEYS: [GraphKey; 7] = [GraphKey::Up, GraphKey::Down, GraphKey::Left, GraphKey::Right, GraphKey::ZoomIn, GraphKey::ZoomOut, GraphKey::Shift];

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Stored {
    settings: WikiGraphSettings,
    panel: GraphPanelState,
}

fn parse_stored(raw: &Value) -> Stored {
    let panel = &raw["panel"];
    let sections = &panel["sections"];
    let flag = |value: &Value, fallback: bool| value.as_bool().unwrap_or(fallback);
    let fallback = DEFAULT_GRAPH_PANEL;
    Stored {
        settings: match &raw["settings"] {
            Value::Null => parse_wiki_graph_settings(&json!({})),
            settings => parse_wiki_graph_settings(settings),
        },
        panel: GraphPanelState {
            open: flag(&panel["open"], fallback.open),
            sections: GraphSections {
                filter: flag(&sections["filter"], fallback.sections.filter),
                display: flag(&sections["display"], fallback.sections.display),
                forces: flag(&sections["forces"], fallback.sections.forces),
            },
        },
    }
}

fn graph_key(key: &Key) -> Option<GraphKey> {
    match key {
        Key::ArrowUp => Some(GraphKey::Up),
        Key::ArrowDown => Some(GraphKey::Down),
        Key::ArrowLeft => Some(GraphKey::Left),
        Key::ArrowRight => Some(GraphKey::Right),
        Key::Shift => Some(GraphKey::Shift),
        Key::Character(text) => match text.as_str() {
            "+" | "=" => Some(GraphKey::ZoomIn),
            "-" | "_" => Some(GraphKey::ZoomOut),
            _ => None,
        },
        _ => None,
    }
}

fn focus_still(element: ElementRef) {
    if let Some(element) = element.get() {
        let options = FocusOptions::new();
        options.set_prevent_scroll(true);
        let _ = element.focus_with_options(&options);
    }
}

#[component]
pub fn WikiGraph(shown: bool, revision: i64, current: Option<String>, on_open: EventHandler<String>, on_close: Option<EventHandler<()>>) -> Element {
    let wrap = use_element();
    let canvas = use_element();
    let mut renderer = use_hook(|| CopyValue::new(None::<GraphRenderer>));
    let mut failure = use_signal(|| None::<jskit::Error>);

    let mut stored = use_signal(|| parse_stored(&read_stored(STORAGE_KEY).unwrap_or_default()));
    let Stored { settings, panel } = stored();
    use_layout(stored(), move || {
        write_stored(STORAGE_KEY, &*stored.peek());
    });

    let mut seen_revision = use_signal(|| revision);
    use_layout((shown, revision), move || {
        if shown && *seen_revision.peek() != revision {
            seen_revision.set(revision);
        }
    });

    let typed = jskit::text::trim(&settings.search).to_owned();
    let search = use_debounced(typed.clone(), SEARCH_DELAY_MS);
    let args = WikiGraphArgs {
        include_unresolved: Some(!settings.hide_unresolved),
        include_orphans: Some(settings.show_orphans),
        search: Some(search.clone()).filter(|search| !search.is_empty()),
        ..Default::default()
    };
    let graph = use_query_with::<WikiGraphValue>(intents::WikiGraph::NAME, Some(args), seen_revision());
    let mut data = use_signal(|| None::<Rc<WikiGraphValue>>);
    let version = graph.version();
    use_layout(version, move || {
        if let Some(value) = graph.data() {
            data.set(Some(Rc::new(value)));
        }
    });

    use_mount({
        let settings = settings.clone();
        move || {
            let node = wrap.get()?;
            let canvas = canvas.get()?.dyn_into::<HtmlCanvasElement>().ok()?;
            let instance = match GraphRenderer::new(canvas, settings, on_open) {
                Ok(instance) => instance,
                Err(error) => {
                    failure.set(Some(error));
                    return None;
                }
            };
            renderer.set(Some(instance.clone()));
            let watch = watch_resize(&[&node], {
                let (instance, node) = (instance.clone(), node.clone());
                move || {
                    let rect = node.rect();
                    instance.resize(rect.width, rect.height);
                }
            });
            let skin = on_theme_skin({
                let instance = instance.clone();
                move || instance.refresh_palette()
            });
            Some(move || {
                drop((watch, skin));
                instance.destroy();
                renderer.set(None);
            })
        }
    });

    let with_renderer = move |run: &dyn Fn(&GraphRenderer)| {
        if let Some(renderer) = &*renderer.peek() {
            run(renderer);
        }
    };

    use_layout(settings.clone(), {
        let settings = settings.clone();
        move || with_renderer(&|renderer| renderer.set_settings(settings.clone()))
    });

    let drawn = data().map(Shared);
    use_layout(drawn.clone(), {
        let drawn = drawn.clone();
        move || {
            if let Some(Shared(data)) = &drawn {
                with_renderer(&|renderer| renderer.set_data(data));
            }
        }
    });

    use_layout((current.clone(), drawn.clone()), move || with_renderer(&|renderer| renderer.set_focus(current.as_deref())));

    use_layout(shown, move || {
        with_renderer(&|renderer| renderer.set_shown(shown));
        if shown {
            focus_still(wrap);
        }
    });

    let press = move |event: KeyboardEvent, down: bool| {
        let own = event.native_target().and_then(|target| target.dyn_into::<web_sys::HtmlElement>().ok());
        if own.is_none() || own != wrap.get() {
            return;
        }
        let Some(key) = graph_key(&event.key()) else { return };
        if key != GraphKey::Shift {
            let held = event.modifiers();
            if held.meta() || held.ctrl() || held.alt() {
                return;
            }
            event.prevent_default();
        }
        with_renderer(&|renderer| renderer.set_key(key, down));
    };
    let release_keys = move |_| {
        with_renderer(&|renderer| GRAPH_KEYS.into_iter().for_each(|key| renderer.set_key(key, false)));
    };

    if let Some(error) = failure() {
        return Err(dioxus::CapturedError::from_display(error).into());
    }

    let overlay = match &drawn {
        None => Some(match graph.error() {
            Some(error) => rsx! {
                Empty { title: error }
            },
            None => rsx! {
                div { class: "graph-loading", Spinner {} }
            },
        }),
        Some(Shared(data)) if data.nodes.is_empty() => Some(rsx! {
            Empty { title: data.empty_title.clone(), hint: data.empty_message.clone() }
        }),
        Some(_) => None,
    };
    let stats = drawn.as_ref().map(|Shared(data)| data.stats_label.clone());
    let searching = typed.chars().count() >= 2 && (graph.loading() || search != typed);
    let start_content = rsx! {
        BackButton {}
        span { class: "wiki-graph-title",
            icons::Waypoints { size: 16, class: "wiki-tree-icon" }
            Text { r#type: TextType::Body, weight: TextWeight::Semibold, max_lines: 1, {t!("Document link graph")} }
            if let Some(stats) = stats {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, max_lines: 1, class: "wiki-graph-stats", "{stats}" }
            }
        }
    };
    let end_content = rsx! {
        IconButton {
            label: t!("Fit the whole graph in view."),
            on_click: move |_| with_renderer(&|renderer| renderer.fit()),
            icons::Scan { size: 16 }
        }
        IconButton {
            label: if panel.open { t!("Close graph settings.") } else { t!("Open graph settings.") },
            aria_pressed: panel.open,
            on_click: move |_| {
                let mut stored = stored.write();
                stored.panel.open = !stored.panel.open;
            },
            icons::Settings2 { size: 16 }
        }
        if let Some(on_close) = on_close {
            IconButton { label: t!("Go back to the document you were reading."), on_click: move |_| on_close.call(()), icons::X { size: 16 } }
        }
    };

    rsx! {
        div { class: "wiki-graph",
            Toolbar { label: t!("Graph"), size: ToolbarSize::Sm, gap: 1, class: "wiki-toolbar", start_content, end_content }
            div {
                onmounted: wrap.mount(),
                class: "graph-view",
                tabindex: 0,
                role: "group",
                "aria-label": t!("Document link graph. Use the arrow keys to move and + or - to zoom."),
                onkeydown: move |event| press(event, true),
                onkeyup: move |event| press(event, false),
                onfocusout: release_keys,
                canvas { onmounted: canvas.mount(), class: "graph-canvas" }
                if let Some(overlay) = overlay {
                    div { class: "graph-overlay", {overlay} }
                }
                GraphControls {
                    settings,
                    panel,
                    on_change: move |change: GraphChange| change.apply(&mut stored.write().settings),
                    on_panel: move |next| stored.write().panel = next,
                    searching,
                    on_reset: move |()| stored.write().settings = WikiGraphSettings::default(),
                }
            }
        }
    }
}

#[derive(Clone)]
struct Shared(Rc<WikiGraphValue>);

impl PartialEq for Shared {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 저장된_그래프_설정이_없으면_기본값이다() {
        let stored = parse_stored(&Value::Null);
        assert_eq!(stored.settings, WikiGraphSettings::default());
        assert_eq!(stored.panel, DEFAULT_GRAPH_PANEL);
    }

    #[test]
    fn 저장된_패널은_참거짓만_읽는다() {
        let stored = parse_stored(&json!({ "settings": { "showArrow": true }, "panel": { "open": true, "sections": { "filter": "yes", "forces": true } } }));
        assert!(stored.settings.show_arrow);
        assert_eq!(stored.panel, GraphPanelState { open: true, sections: GraphSections { filter: false, display: false, forces: true } });
    }

    #[test]
    fn 저장하고_다시_읽으면_같다() {
        let mut settings = WikiGraphSettings::default();
        GraphChange::Search("지도".to_owned()).apply(&mut settings);
        GraphChange::Slide(crate::graph_controls::GraphSlider::LinkDistance, 120.0).apply(&mut settings);
        let stored = Stored { settings, panel: GraphPanelState { open: true, sections: GraphSections { display: true, ..Default::default() } } };
        let raw = jskit::json::to_value(&stored);
        assert_eq!(raw["settings"]["linkDistance"], json!(120));
        assert_eq!(parse_stored(&raw), stored);
    }

    #[test]
    fn 화살표와_더하기_빼기와_시프트만_그래프_키다() {
        let of = |text: &str| graph_key(&Key::Character(text.to_owned()));
        assert_eq!(graph_key(&Key::ArrowLeft), Some(GraphKey::Left));
        assert_eq!(graph_key(&Key::Shift), Some(GraphKey::Shift));
        assert_eq!((of("+"), of("=")), (Some(GraphKey::ZoomIn), Some(GraphKey::ZoomIn)));
        assert_eq!((of("-"), of("_")), (Some(GraphKey::ZoomOut), Some(GraphKey::ZoomOut)));
        assert_eq!(of("a"), None);
    }
}
