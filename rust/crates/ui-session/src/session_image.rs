use std::cell::RefCell;

use futures::FutureExt;
use futures::future::{LocalBoxFuture, Shared};
use indexmap::IndexMap;
use shared_protocol::{SessionImageArgs, intents};
use shared_session::ImageRef;
use ui_base::prelude::*;
use ui_kit::{Dialog, DialogWidth};
use wasm_bindgen::JsCast;
use web_sys::HtmlImageElement;

use crate::local::{PixelSize, fitted_image_size};
use crate::use_session::{SessionIntents, use_session_intent};

#[derive(Clone, Copy, PartialEq)]
pub struct ImageSessionContext(Signal<Option<String>>);

pub fn use_image_session_provider(session_id: Option<String>) {
    let initial = session_id.clone();
    let ImageSessionContext(mut held) = use_context_provider(|| ImageSessionContext(Signal::new(initial)));
    if *held.peek() != session_id {
        held.set(session_id);
    }
}

pub fn use_image_session() -> Option<String> {
    use_hook(try_consume_context::<ImageSessionContext>).and_then(|ImageSessionContext(id)| id())
}

const CACHE_LIMIT: usize = 120;
const VIEWER_FRAME: PixelSize = PixelSize { width: 96.0, height: 136.0 };

type Loading = Shared<LocalBoxFuture<'static, Option<String>>>;

thread_local! {
    static CACHE: RefCell<IndexMap<String, Loading>> = RefCell::default();
}

fn load(intent: SessionIntents, session_id: &str, image_id: &str) -> Loading {
    let key = format!("{session_id}:{image_id}");
    if let Some(known) = CACHE.with_borrow(|cache| cache.get(&key).cloned()) {
        return known;
    }
    let reply = intent.call::<intents::SessionImage>(SessionImageArgs { id: session_id.to_owned(), image_id: image_id.to_owned() });
    let loading = async move { reply.await.ok().flatten().map(|image| format!("data:{};base64,{}", image.media_type, image.data)) }.boxed_local().shared();
    CACHE.with_borrow_mut(|cache| {
        if cache.len() >= CACHE_LIMIT {
            cache.shift_remove_index(0);
        }
        cache.insert(key, loading.clone());
    });
    loading
}

#[component]
pub fn SessionImages(images: Option<Vec<ImageRef>>) -> Element {
    let Some((session_id, images)) = use_image_session().zip(images).filter(|(_, images)| !images.is_empty()) else { return rsx! {} };
    rsx! {
        div { class: "ss-images",
            for image in images {
                SessionImage { key: "{image.id}", session_id: session_id.clone(), image_id: image.id }
            }
        }
    }
}

#[component]
fn SessionImage(session_id: String, image_id: String) -> Element {
    let intent = use_session_intent();
    let mut source = use_signal(|| None::<Option<String>>);
    use_layout((session_id.clone(), image_id.clone()), move || {
        let loading = load(intent, &session_id, &image_id);
        let task = spawn(async move { source.set(Some(loading.await)) });
        move || task.cancel()
    });
    match source() {
        None => rsx! { span { class: "ss-image", "data-pending": "true" } },
        Some(None) => rsx! { span { class: "ss-image", "data-missing": "true", {t!("This image is no longer available")} } },
        Some(Some(source)) => rsx! { ZoomImage { class: "ss-image", source } },
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Zoom {
    open: bool,
    natural: PixelSize,
}

#[component]
pub fn ZoomImage(source: String, class: String) -> Element {
    let mut zoom = use_signal(|| None::<Zoom>);
    let thumbnail = use_element();
    let open = move |_: MouseEvent| {
        let Some(image) = thumbnail.element().and_then(|element| element.dyn_into::<HtmlImageElement>().ok()).filter(|image| image.natural_width() > 0) else {
            return;
        };
        zoom.set(Some(Zoom { open: true, natural: PixelSize { width: f64::from(image.natural_width()), height: f64::from(image.natural_height()) } }));
    };
    rsx! {
        button { r#type: "button", class, title: t!("Enlarge"), "aria-label": t!("Enlarge image"), onclick: open,
            img { onmounted: thumbnail.mount(), src: "{source}", alt: "" }
        }
        if let Some(Zoom { open, natural }) = zoom() {
            ImageViewer {
                open, source: source.clone(), natural,
                on_close: move |()| {
                    if let Some(zoom) = zoom.write().as_mut() {
                        zoom.open = false;
                    }
                },
            }
        }
    }
}

#[component]
fn ImageViewer(open: bool, source: String, natural: PixelSize, on_close: EventHandler<()>) -> Element {
    let bounds = use_viewer_bounds(open);
    let mut actual = use_signal(|| false);
    let (scroller, image) = (use_element(), use_element());
    let mut focus = use_hook(|| CopyValue::new(None::<(f64, f64)>));
    let fitted = fitted_image_size(natural, bounds);
    let zoomable = fitted.width < natural.width;
    let shown = if actual() && zoomable { natural } else { fitted };

    use_layout(open, move || {
        if !open && *actual.peek() {
            actual.set(false);
        }
    });

    let is_actual = actual();
    use_layout(is_actual, move || {
        let Some(((x, y), element)) = (*focus.peek()).zip(scroller.get()).filter(|_| is_actual) else { return };
        element.set_scroll_x(x * f64::from(element.scroll_width()) - f64::from(element.client_width()) / 2.0);
        element.set_scroll_y(y * f64::from(element.scroll_height()) - f64::from(element.client_height()) / 2.0);
    });

    let toggle = move |event: MouseEvent| {
        let Some(area) = image.get().map(|image| image.rect()) else { return };
        let (x, y) = event.point();
        focus.set(Some(((x - area.left) / area.width, (y - area.top) / area.height)));
        actual.toggle();
    };
    let click: Vec<Attribute> = zoomable.then(|| onclick(toggle)).into_iter().collect();
    let zooming = zoomable.then_some(if is_actual { "out" } else { "in" });
    rsx! {
        Dialog { open, on_close, width: DialogWidth::Content,
            div { onmounted: scroller.mount(), class: "ss-zoom", style: "max-width:{bounds.width}px;max-height:{bounds.height}px",
                img { onmounted: image.mount(), src: "{source}", alt: "", width: "{shown.width}", height: "{shown.height}", "data-zoom": zooming, ..click }
            }
            if zoomable {
                div { class: "caption ss-zoom-hint", if is_actual { {t!("Click to fit the window")} } else { {t!("Click to view at actual size")} } }
            }
        }
    }
}

fn use_viewer_bounds(active: bool) -> PixelSize {
    let mut bounds = use_signal(viewer_bounds);
    let mut update = move || {
        let next = viewer_bounds();
        if *bounds.peek() != next {
            bounds.set(next);
        }
    };
    use_layout(active, move || {
        if active {
            update();
        }
    });
    use_listener_when(active, Target::Window, "resize", ListenerOptions::default(), move |_: web_sys::Event| update());
    bounds()
}

fn viewer_bounds() -> PixelSize {
    let side = |value: std::result::Result<wasm_bindgen::JsValue, wasm_bindgen::JsValue>| value.ok().and_then(|value| value.as_f64()).unwrap_or_default();
    PixelSize { width: (side(window().inner_width()) - VIEWER_FRAME.width).max(1.0), height: (side(window().inner_height()) - VIEWER_FRAME.height).max(1.0) }
}
