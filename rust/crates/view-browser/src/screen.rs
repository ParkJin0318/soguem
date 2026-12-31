use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use js_sys::{Array, ArrayBuffer, Object, Reflect, Uint8Array};
use jskit::{Num, json, num};
use shared_protocol::{BROWSER_SCREEN_STREAM, BrowserInput, BrowserMouseButton, BrowserMouseEvent, BrowserNotice, decode_browser_frame};
use ui_base::prelude::*;
use ui_kit::{InlineError, Spinner, write_clipboard};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    Blob, BlobPropertyBag, CanvasRenderingContext2d, CloseEvent, FocusOptions, HtmlCanvasElement, HtmlTextAreaElement, ImageBitmap, MessageEvent,
    ResizeObserver, ResizeObserverEntry, WebSocket,
};

use crate::keyboard::{KeyLike, KeyPhase, key_input, modifiers_of};

const BUTTONS: [(BrowserMouseButton, u16); 3] = [(BrowserMouseButton::Left, 1), (BrowserMouseButton::Middle, 4), (BrowserMouseButton::Right, 2)];
const LEAST_SIDE: i64 = 200;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extent {
    pub width: f64,
    pub height: f64,
}

pub fn page_scale() -> f64 {
    let ratio = window().device_pixel_ratio();
    if ratio.is_nan() || ratio == 0.0 { 1.0 } else { ratio.clamp(1.0, 3.0) }
}

fn viewport_input(room: Extent, scale: f64) -> BrowserInput {
    let side = |length: f64| LEAST_SIDE.max(length.floor() as i64);
    BrowserInput::Viewport { width: side(room.width), height: side(room.height), scale: Num(scale) }
}

fn fitted_style(target: Extent, room: Extent) -> String {
    let scale = (room.width / target.width).min(room.height / target.height).min(1.0);
    format!("width: {}px; height: {}px;", (target.width * scale).floor(), (target.height * scale).floor())
}

fn page_point((x, y): (f64, f64), rect: Rect, page: Option<Extent>) -> (Num, Num) {
    let page = page.unwrap_or(Extent { width: rect.width, height: rect.height });
    let along = |at: f64, room: f64, size: f64| Num(num::round(at.max(0.0).min(room) / room * size));
    (along(x - rect.left, rect.width, page.width), along(y - rect.top, rect.height, page.height))
}

fn pressed_button(index: i16) -> Option<BrowserMouseButton> {
    BUTTONS.get(usize::try_from(index).ok()?).map(|(button, _)| *button)
}

fn held_button(buttons: u16) -> BrowserMouseButton {
    BUTTONS.iter().find(|(_, bit)| buttons & bit != 0).map_or(BrowserMouseButton::None, |(button, _)| *button)
}

fn wheel_unit(mode: u32, page_height: f64) -> f64 {
    match mode {
        1 => 16.0,
        2 => page_height,
        _ => 1.0,
    }
}

struct Painter {
    canvas: HtmlCanvasElement,
    context: Option<CanvasRenderingContext2d>,
    disposed: Cell<bool>,
    drawing: Cell<bool>,
    next: RefCell<Option<Vec<u8>>>,
    painted: Box<dyn Fn(Extent)>,
}

impl Painter {
    fn receive(self: &Rc<Self>, bytes: Vec<u8>) {
        if self.drawing.get() {
            self.next.replace(Some(bytes));
            return;
        }
        self.drawing.set(true);
        let painter = self.clone();
        spawn_local(async move {
            let mut current = Some(bytes);
            while let Some(bytes) = current {
                painter.draw(&bytes).await;
                current = painter.next.take().filter(|_| !painter.disposed.get());
            }
            painter.drawing.set(false);
        });
    }

    async fn draw(&self, bytes: &[u8]) {
        let Some(frame) = decode_browser_frame(bytes) else { return };
        let Ok(bitmap) = bitmap_of(frame.jpeg).await else { return };
        if !self.disposed.get() {
            if self.canvas.width() != bitmap.width() {
                self.canvas.set_width(bitmap.width());
            }
            if self.canvas.height() != bitmap.height() {
                self.canvas.set_height(bitmap.height());
            }
            if let Some(context) = &self.context {
                let _ = context.draw_image_with_image_bitmap(&bitmap, 0.0, 0.0);
            }
            let side = |sent: i64, drawn: u32| if sent == 0 { f64::from(drawn) } else { sent as f64 };
            (self.painted)(Extent { width: side(frame.width, bitmap.width()), height: side(frame.height, bitmap.height()) });
        }
        bitmap.close();
    }
}

async fn bitmap_of(jpeg: &[u8]) -> Result<ImageBitmap, JsValue> {
    let kind = BlobPropertyBag::new();
    kind.set_type("image/jpeg");
    let blob = Blob::new_with_u8_array_sequence_and_options(&Array::of1(&Uint8Array::from(jpeg)), &kind)?;
    let bitmap = JsFuture::from(window().create_image_bitmap_with_blob(&blob)?).await?;
    Ok(bitmap.unchecked_into())
}

fn canvas_context(canvas: &HtmlCanvasElement) -> Option<CanvasRenderingContext2d> {
    let options = Object::new();
    let _ = Reflect::set(&options, &"alpha".into(), &false.into());
    let _ = Reflect::set(&options, &"desynchronized".into(), &true.into());
    canvas.get_context_with_context_options("2d", &options).ok().flatten().map(JsCast::unchecked_into)
}

#[component]
pub fn BrowserScreen(session_id: String, fixed: Option<(i64, i64)>, tab: String) -> Element {
    let core = use_core();
    let host = use_element();
    let canvas = use_element();
    let keys = use_element();
    let mut socket = use_hook(|| CopyValue::new(None::<WebSocket>));
    let page = use_hook(|| CopyValue::new(None::<Extent>));
    let mut pressed = use_hook(|| CopyValue::new(HashSet::<String>::new()));
    let frame_size = use_signal(|| None::<Extent>);
    let mut room = use_signal(|| None::<Extent>);
    let mut measurements = use_signal(|| 0u32);
    let mut painted = use_signal(|| false);
    let mut problem = use_signal(|| None::<String>);
    let mut composing = use_signal(String::new);
    let mut attempt = use_signal(|| 0u32);

    let send = move |input: BrowserInput| {
        if let Some(open) = socket.peek().as_ref().filter(|socket| socket.ready_state() == WebSocket::OPEN) {
            let _ = open.send_with_str(&json::stringify(&input));
        }
    };

    use_mount(move || {
        let element = host.element()?;
        let scope = ScopeHandle::current();
        let measured = Closure::<dyn FnMut(Vec<ResizeObserverEntry>)>::new(move |entries: Vec<ResizeObserverEntry>| {
            let Some(rect) = entries.first().map(ResizeObserverEntry::content_rect).filter(|rect| rect.width() >= 1.0 && rect.height() >= 1.0) else { return };
            scope.run(|| {
                room.set(Some(Extent { width: rect.width(), height: rect.height() }));
                measurements += 1;
            });
        });
        let observer = ResizeObserver::new(measured.as_ref().unchecked_ref()).ok()?;
        observer.observe(&element);
        Some(move || {
            observer.disconnect();
            drop(measured);
        })
    });

    use_layout((measurements(), fixed, painted()), move || {
        if let Some(room) = room.peek().filter(|_| fixed.is_none()) {
            send(viewport_input(room, page_scale()));
        }
    });

    use_layout(tab, move || painted.set(false));

    use_layout((session_id.clone(), attempt()), move || {
        let element: HtmlCanvasElement = canvas.element()?.unchecked_into();
        let Some(opened) = core.open_stream(BROWSER_SCREEN_STREAM, &[("session", &session_id)]) else {
            problem.set(Some(t!("Not connected to the core.")));
            return None;
        };
        problem.set(None);
        painted.set(false);
        socket.set(Some(opened.clone()));
        let scope = ScopeHandle::current();
        let shown = scope.clone();
        let painter = Rc::new(Painter {
            context: canvas_context(&element),
            canvas: element,
            disposed: Cell::new(false),
            drawing: Cell::new(false),
            next: RefCell::default(),
            painted: Box::new(move |size| {
                let (mut page, mut frame_size, mut painted) = (page, frame_size, painted);
                shown.run(|| {
                    if *page.peek() != Some(size) {
                        page.set(Some(size));
                        frame_size.set(Some(size));
                    }
                    if !*painted.peek() {
                        painted.set(true);
                    }
                });
            }),
        });
        let (heard, noticed) = (painter.clone(), scope.clone());
        let message = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
            let data = event.data();
            let Some(text) = data.as_string() else {
                heard.receive(Uint8Array::new(data.unchecked_ref::<ArrayBuffer>()).to_vec());
                return;
            };
            match json::parse(&text).and_then(|notice| serde_json::from_value(notice).ok()) {
                Some(BrowserNotice::Clipboard { text }) => write_clipboard(&text),
                Some(BrowserNotice::Error { message }) => noticed.run(|| problem.set(Some(message))),
                None => {}
            }
        });
        let closed = Closure::<dyn FnMut(CloseEvent)>::new(move |event: CloseEvent| {
            let reason = Some(event.reason()).filter(|reason| !reason.is_empty());
            scope.run(|| problem.set(Some(reason.unwrap_or_else(|| t!("The screen stream was cut off.")))));
        });
        opened.set_onmessage(Some(message.as_ref().unchecked_ref()));
        opened.set_onclose(Some(closed.as_ref().unchecked_ref()));
        Some(move || {
            painter.disposed.set(true);
            socket.set(None);
            opened.set_onmessage(None);
            opened.set_onclose(None);
            let _ = opened.close();
            drop((message, closed));
        })
    });

    let point = move |event: &web_sys::MouseEvent| {
        let rect = canvas.element().map(|canvas| canvas.rect()).unwrap_or_default();
        page_point(client_point(event), rect, *page.peek())
    };
    let pointer = move |event: &PointerEvent| event.native().map(JsCast::unchecked_into::<web_sys::PointerEvent>);
    let click = move |event: &web_sys::PointerEvent, kind: BrowserMouseEvent, button: BrowserMouseButton| {
        let (x, y) = point(event);
        send(BrowserInput::Mouse {
            event: kind,
            x,
            y,
            button: Some(button),
            buttons: Some(i64::from(event.buttons())),
            click_count: Some(i64::from(event.detail().clamp(1, 3))),
            delta_x: None,
            delta_y: None,
            modifiers: Some(modifiers_of(event)),
        });
    };
    let press = move |event: PointerEvent| {
        let Some(native) = pointer(&event) else { return };
        let Some(button) = pressed_button(native.button()) else { return };
        event.prevent_default();
        if let Some(keys) = keys.get() {
            let options = FocusOptions::new();
            options.set_prevent_scroll(true);
            let _ = keys.focus_with_options(&options);
        }
        if let Some(canvas) = canvas.element() {
            let _ = canvas.set_pointer_capture(native.pointer_id());
        }
        click(&native, BrowserMouseEvent::MousePressed, button);
    };
    let release = move |event: PointerEvent| {
        let Some(native) = pointer(&event) else { return };
        if let Some(button) = pressed_button(native.button()) {
            click(&native, BrowserMouseEvent::MouseReleased, button);
        }
    };
    let drag = move |event: PointerEvent| {
        let Some(native) = pointer(&event) else { return };
        let (x, y) = point(&native);
        send(BrowserInput::Mouse {
            event: BrowserMouseEvent::MouseMoved,
            x,
            y,
            button: Some(held_button(native.buttons())),
            buttons: Some(i64::from(native.buttons())),
            click_count: None,
            delta_x: None,
            delta_y: None,
            modifiers: Some(modifiers_of(&native)),
        });
    };
    use_listener_with(Target::Element(canvas), "wheel", ListenerOptions { capture: false, passive: Some(false) }, move |event| {
        event.prevent_default();
        let event: web_sys::WheelEvent = event.unchecked_into();
        let unit = wheel_unit(event.delta_mode(), canvas.element().map(|canvas| canvas.rect().height).unwrap_or_default());
        let (x, y) = point(&event);
        send(BrowserInput::Mouse {
            event: BrowserMouseEvent::MouseWheel,
            x,
            y,
            button: None,
            buttons: None,
            click_count: None,
            delta_x: Some(Num(event.delta_x() * unit)),
            delta_y: Some(Num(event.delta_y() * unit)),
            modifiers: Some(modifiers_of(&event)),
        });
    });

    let key_down = move |event: KeyboardEvent| {
        let Some(native) = event.native().map(JsCast::unchecked_into::<web_sys::KeyboardEvent>) else { return };
        let like = KeyLike::from(&native);
        if native.is_composing() || native.key_code() == 229 || like.key == "Dead" || like.key == "Process" {
            return;
        }
        if like.meta_key && ["c", "x", "v"].contains(&like.key.to_lowercase().as_str()) {
            return;
        }
        let Some(input) = key_input(&like, KeyPhase::Down) else { return };
        event.prevent_default();
        pressed.write().insert(like.code);
        send(input);
    };
    let key_up = move |event: KeyboardEvent| {
        let Some(native) = event.native().map(JsCast::unchecked_into::<web_sys::KeyboardEvent>) else { return };
        let like = KeyLike::from(&native);
        if pressed.write().remove(&like.code) {
            key_input(&like, KeyPhase::Up).into_iter().for_each(send);
        }
    };
    let composed = move |event: CompositionEvent| {
        composing.set(String::new());
        if let Some(keys) = keys.element() {
            keys.unchecked_into::<HtmlTextAreaElement>().set_value("");
        }
        let text = event.data().data();
        if !text.is_empty() {
            send(BrowserInput::Text { text });
        }
    };
    let paste = move |event: ClipboardEvent| {
        event.prevent_default();
        let native = event.native().map(JsCast::unchecked_into::<web_sys::ClipboardEvent>);
        let text = native.and_then(|event| event.clipboard_data()?.get_data("text/plain").ok()).unwrap_or_default();
        if !text.is_empty() {
            send(BrowserInput::Text { text });
        }
    };

    let target = fixed.map(|(width, height)| Extent { width: width as f64, height: height as f64 }).or(frame_size());
    let style = target.zip(room()).map(|(target, room)| fitted_style(target, room));

    rsx! {
        div { class: "bw-screen", "data-fixed": fixed.map(|_| ""), onmounted: host.mount(),
            canvas {
                class: "bw-canvas",
                "data-painted": "{painted}",
                style,
                "aria-label": t!("Browser screen"),
                onmounted: canvas.mount(),
                onpointerdown: press,
                onpointerup: release,
                onpointercancel: release,
                onpointermove: drag,
                oncontextmenu: |event| event.prevent_default(),
            }
            textarea {
                class: "bw-keys",
                "aria-label": t!("Browser keyboard input"),
                "autocapitalize": "off",
                "autocomplete": "off",
                "autocorrect": "off",
                "spellcheck": "false",
                onmounted: keys.mount(),
                onkeydown: key_down,
                onkeyup: key_up,
                oncompositionupdate: move |event| composing.set(event.data().data()),
                oncompositionend: composed,
                onpaste: paste,
                oncopy: move |event| {
                    event.prevent_default();
                    send(BrowserInput::Copy { cut: None });
                },
                oncut: move |event| {
                    event.prevent_default();
                    send(BrowserInput::Copy { cut: Some(true) });
                },
                onfocusout: move |_| {
                    pressed.write().clear();
                    composing.set(String::new());
                },
            }
            if !composing.read().is_empty() {
                div { class: "bw-composing", "aria-hidden": "true", "{composing}" }
            }
            if let Some(message) = problem() {
                div { class: "bw-overlay",
                    InlineError { message, on_retry: move |()| attempt += 1 }
                }
            } else if !painted() {
                div { class: "bw-overlay",
                    Spinner { size: 18 }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: Extent = Extent { width: 1280.0, height: 800.0 };

    fn rect(left: f64, top: f64, width: f64, height: f64) -> Rect {
        Rect { left, top, right: left + width, bottom: top + height, width, height }
    }

    #[test]
    fn 화면은_자리에_맞게_줄고_커지지_않는다() {
        assert_eq!(fitted_style(PAGE, Extent { width: 640.5, height: 900.0 }), "width: 640px; height: 400px;");
        assert_eq!(fitted_style(PAGE, Extent { width: 3000.0, height: 3000.0 }), "width: 1280px; height: 800px;");
    }

    #[test]
    fn 자리_크기는_내림하고_최소를_지킨다() {
        let sent = json::stringify(&viewport_input(Extent { width: 460.7, height: 120.0 }, 1.5));
        assert_eq!(json::parse(&sent), json::parse(r#"{"type":"viewport","width":460,"height":200,"scale":1.5}"#));
    }

    #[test]
    fn 누른_자리를_페이지_좌표로_바꾼다() {
        let shown = rect(100.0, 50.0, 640.0, 400.0);
        assert_eq!(page_point((420.0, 250.0), shown, Some(PAGE)), (Num(640.0), Num(400.0)));
        assert_eq!(page_point((0.0, 9000.0), shown, Some(PAGE)), (Num(0.0), Num(800.0)));
        assert_eq!(page_point((101.4, 51.6), shown, None), (Num(1.0), Num(2.0)));
    }

    #[test]
    fn 마우스_단추를_이름으로_바꾼다() {
        assert_eq!([0, 1, 2].map(pressed_button), [Some(BrowserMouseButton::Left), Some(BrowserMouseButton::Middle), Some(BrowserMouseButton::Right)]);
        assert_eq!([-1, 3, 4].map(pressed_button), [None; 3]);
        assert_eq!([0, 1, 2, 4, 6, 7, 8].map(held_button).map(|button| button.to_string()), ["none", "left", "right", "middle", "middle", "left", "none"]);
        assert_eq!([0, 1, 2].map(|mode| wheel_unit(mode, 300.0)), [1.0, 16.0, 300.0]);
    }
}
