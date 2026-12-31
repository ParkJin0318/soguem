use jskit::{Num, num};
use shared_protocol::devices::screen::{ScreenInput, ScreenModifier, ScreenNotice, ScreenTouchPhase};
use shared_protocol::{DEVICE_SCREEN_STREAM, DeviceView};
use ui_base::prelude::*;
use ui_kit::{InlineError, Spinner};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{ResizeObserver, ResizeObserverEntry};

use crate::screen_client::{ScreenClient, ScreenClientEvents};

const REOPEN_GROWTH: f64 = 1.4;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Extent {
    width: f64,
    height: f64,
}

fn wanted_size(room: Extent, scale: f64) -> Extent {
    Extent { width: num::round(room.width * scale), height: num::round(room.height * scale) }
}

fn grown_request(current: Option<Extent>, wanted: Extent) -> Option<Extent> {
    match current {
        Some(current) if wanted.width <= current.width * REOPEN_GROWTH && wanted.height <= current.height * REOPEN_GROWTH => Some(current),
        _ => Some(wanted),
    }
}

fn fitted_style(screen: Extent, room: Extent) -> String {
    let scale = (room.width / screen.width).min(room.height / screen.height);
    format!("width: {}px; height: {}px;", (screen.width * scale).floor(), (screen.height * scale).floor())
}

fn screen_point((x, y): (f64, f64), rect: Rect) -> (Num, Num) {
    (Num(((x - rect.left) / rect.width).clamp(0.0, 1.0)), Num(((y - rect.top) / rect.height).clamp(0.0, 1.0)))
}

fn scroll_input(at: (f64, f64), delta: (f64, f64), mode: u32, rect: Rect) -> ScreenInput {
    let (x, y) = screen_point(at, rect);
    let unit = match mode {
        1 => 16.0,
        2 => rect.height,
        _ => 1.0,
    };
    ScreenInput::Scroll { x, y, dx: Num(delta.0 * unit / rect.width), dy: Num(delta.1 * unit / rect.height) }
}

pub(crate) fn screen_modifiers(shift: bool, control: bool, option: bool, command: bool) -> Vec<ScreenModifier> {
    let held = [(shift, ScreenModifier::Shift), (control, ScreenModifier::Control), (option, ScreenModifier::Option), (command, ScreenModifier::Command)];
    held.into_iter().filter_map(|(is_held, modifier)| is_held.then_some(modifier)).collect()
}

#[component]
pub fn DeviceScreen(device: DeviceView, client_ref: CopyValue<Option<ScreenClient>>) -> Element {
    let core = use_core();
    let host = use_element();
    let canvas = use_element();
    let screen = use_signal(|| None::<Extent>);
    let mut room = use_signal(|| None::<Extent>);
    let mut painted = use_signal(|| false);
    let mut problem = use_signal(|| None::<String>);
    let mut attempt = use_signal(|| 0u32);
    let mut request = use_signal(|| None::<Extent>);
    let mut touching = use_hook(|| CopyValue::new(false));

    use_mount(move || {
        let element = host.element()?;
        let scope = ScopeHandle::current();
        let measured = Closure::<dyn FnMut(Vec<ResizeObserverEntry>)>::new(move |entries: Vec<ResizeObserverEntry>| {
            let Some(rect) = entries.first().map(ResizeObserverEntry::content_rect).filter(|rect| rect.width() >= 1.0 && rect.height() >= 1.0) else { return };
            scope.run(|| {
                let next = Extent { width: rect.width(), height: rect.height() };
                room.set(Some(next));
                let ratio = window().device_pixel_ratio();
                let scale = if ratio.is_nan() || ratio == 0.0 { 1.0 } else { ratio };
                let asked = grown_request(*request.peek(), wanted_size(next, scale));
                if asked != *request.peek() {
                    request.set(asked);
                }
            });
        });
        let observer = ResizeObserver::new(measured.as_ref().unchecked_ref()).ok()?;
        observer.observe(&element);
        Some(move || {
            observer.disconnect();
            drop(measured);
        })
    });

    use_layout((device.id.clone(), attempt(), request()), {
        let id = device.id.clone();
        let mut client_ref = client_ref;
        move || {
            let element = canvas.element()?;
            let Extent { width, height } = (*request.peek())?;
            let Some(socket) = core.open_stream(DEVICE_SCREEN_STREAM, &[("device", &id), ("width", &width.to_string()), ("height", &height.to_string())])
            else {
                problem.set(Some(t!("Not connected to the core.")));
                return None;
            };
            problem.set(None);
            painted.set(false);
            let scope = ScopeHandle::current();
            let (noticed, shown) = (scope.clone(), scope.clone());
            let show = move |message: String| {
                let mut problem = problem;
                problem.set(Some(message));
            };
            let events = ScreenClientEvents {
                notice: Box::new(move |notice| {
                    let mut screen = screen;
                    noticed.run(|| match notice {
                        ScreenNotice::Screen { width, height } => screen.set(Some(Extent { width: width as f64, height: height as f64 })),
                        ScreenNotice::Error { message } => show(message),
                    });
                }),
                painted: Box::new(move || {
                    let mut painted = painted;
                    shown.run(|| painted.set(true));
                }),
                closed: Box::new(move |reason| scope.run(|| show(reason.unwrap_or_else(|| t!("The screen stream was cut off."))))),
            };
            let client = ScreenClient::new(socket, element.unchecked_into(), events);
            client_ref.set(Some(client.clone()));
            Some(move || {
                if let Ok(mut held) = client_ref.try_write()
                    && held.as_ref() == Some(&client)
                {
                    *held = None;
                }
                client.dispose();
            })
        }
    });

    let send = move |input: ScreenInput| {
        if let Some(client) = client_ref.peek().as_ref() {
            client.send(&input);
        }
    };
    let shape = move || canvas.element().map(|canvas| canvas.rect()).unwrap_or_default();
    let touch = move |event: &web_sys::PointerEvent, phase: ScreenTouchPhase| {
        let (x, y) = screen_point(client_point(event), shape());
        send(ScreenInput::Touch { phase, x, y });
    };
    let pointer = move |event: &PointerEvent| event.native().map(JsCast::unchecked_into::<web_sys::PointerEvent>);
    let press = move |event: PointerEvent| {
        let Some(native) = pointer(&event).filter(|event| event.button() == 0) else { return };
        canvas.focus();
        if let Some(canvas) = canvas.element() {
            let _ = canvas.set_pointer_capture(native.pointer_id());
        }
        touching.set(true);
        touch(&native, ScreenTouchPhase::Down);
    };
    let drag = move |event: PointerEvent| {
        if let Some(native) = pointer(&event).filter(|_| *touching.peek()) {
            touch(&native, ScreenTouchPhase::Move);
        }
    };
    let release = move |event: PointerEvent| {
        if let Some(native) = pointer(&event).filter(|_| *touching.peek()) {
            touching.set(false);
            touch(&native, ScreenTouchPhase::Up);
        }
    };
    use_listener_with(Target::Element(canvas), "wheel", ListenerOptions { capture: false, passive: Some(false) }, move |event| {
        event.prevent_default();
        let event: web_sys::WheelEvent = event.unchecked_into();
        let at = client_point(&event);
        send(scroll_input(at, (event.delta_x(), event.delta_y()), event.delta_mode(), shape()));
    });
    let key_down = move |event: KeyboardEvent| {
        let Some(native) = event.native().map(JsCast::unchecked_into::<web_sys::KeyboardEvent>) else { return };
        if native.meta_key() || native.is_composing() {
            return;
        }
        event.prevent_default();
        let modifiers = screen_modifiers(native.shift_key(), native.ctrl_key(), native.alt_key(), native.meta_key());
        send(ScreenInput::Key { key: native.key(), code: native.code(), modifiers });
    };
    let paste = move |event: ClipboardEvent| {
        let native = event.native().map(JsCast::unchecked_into::<web_sys::ClipboardEvent>);
        let text = native.and_then(|event| event.clipboard_data()?.get_data("text/plain").ok()).unwrap_or_default();
        if !text.is_empty() {
            event.prevent_default();
            send(ScreenInput::Text { text });
        }
    };

    rsx! {
        div { class: "dv-screen", onmounted: host.mount(),
            canvas {
                class: "dv-canvas",
                tabindex: "0",
                "data-painted": "{painted}",
                style: screen().zip(room()).map(|(screen, room)| fitted_style(screen, room)),
                "aria-label": t!("{name} screen", name = device.name),
                onmounted: canvas.mount(),
                onpointerdown: press,
                onpointermove: drag,
                onpointerup: release,
                onpointercancel: release,
                onkeydown: key_down,
                onpaste: paste,
                oncontextmenu: |event| event.prevent_default(),
            }
            if let Some(message) = problem() {
                div { class: "dv-overlay",
                    InlineError { message, on_retry: move |()| attempt += 1 }
                }
            } else if !painted() {
                div { class: "dv-overlay",
                    Spinner { size: 18 }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOWN: Rect = Rect { left: 100.0, top: 50.0, right: 300.0, bottom: 450.0, width: 200.0, height: 400.0 };

    fn size(width: f64, height: f64) -> Extent {
        Extent { width, height }
    }

    #[test]
    fn 화면은_자리를_채우게_커지고_줄어든다() {
        assert_eq!(fitted_style(size(1080.0, 2340.0), size(460.0, 640.0)), "width: 295px; height: 640px;");
        assert_eq!(fitted_style(size(100.0, 200.0), size(460.0, 640.0)), "width: 320px; height: 640px;");
    }

    #[test]
    fn 자리가_많이_커질_때만_스트림을_다시_연다() {
        let first = grown_request(None, wanted_size(size(460.25, 640.0), 2.0));
        assert_eq!(first, Some(size(921.0, 1280.0)));
        assert_eq!(grown_request(first, size(1200.0, 1700.0)), first);
        assert_eq!(grown_request(first, size(100.0, 100.0)), first);
        assert_eq!(grown_request(first, size(1300.0, 1280.0)), Some(size(1300.0, 1280.0)));
        assert_eq!(grown_request(first, size(921.0, 1800.0)), Some(size(921.0, 1800.0)));
    }

    #[test]
    fn 누른_자리를_화면의_비율로_바꾼다() {
        assert_eq!(screen_point((150.0, 150.0), SHOWN), (Num(0.25), Num(0.25)));
        assert_eq!(screen_point((0.0, 9000.0), SHOWN), (Num(0.0), Num(1.0)));
    }

    #[test]
    fn 바퀴를_화면의_비율로_바꾼다() {
        let dy = |mode| match scroll_input((100.0, 50.0), (0.0, 2.0), mode, SHOWN) {
            ScreenInput::Scroll { dy, .. } => dy.0,
            _ => f64::NAN,
        };
        assert_eq!([0, 1, 2].map(dy), [0.005, 0.08, 2.0]);
    }
}
