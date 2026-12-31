use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use js_sys::{Array, ArrayBuffer, Object, Reflect, Uint8Array};
use jskit::json;
use shared_protocol::devices::screen::{DecodedScreenFrame, ScreenInput, ScreenNotice, decode_screen_frame, rgb_to_rgba};
use ui_base::window;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{Clamped, JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Blob, BlobPropertyBag, CanvasRenderingContext2d, CloseEvent, HtmlCanvasElement, ImageBitmap, ImageData, MessageEvent, WebSocket, console};

#[wasm_bindgen]
extern "C" {
    type VideoDecoder;
    #[wasm_bindgen(constructor, catch)]
    fn new(init: &Object) -> Result<VideoDecoder, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn configure(this: &VideoDecoder, config: &Object) -> Result<(), JsValue>;
    #[wasm_bindgen(method, catch)]
    fn decode(this: &VideoDecoder, chunk: &EncodedVideoChunk) -> Result<(), JsValue>;
    #[wasm_bindgen(method, catch)]
    fn close(this: &VideoDecoder) -> Result<(), JsValue>;
    #[wasm_bindgen(method, getter)]
    fn state(this: &VideoDecoder) -> String;

    type EncodedVideoChunk;
    #[wasm_bindgen(constructor, catch)]
    fn new(init: &Object) -> Result<EncodedVideoChunk, JsValue>;

    type VideoFrame;
    #[wasm_bindgen(method, getter, js_name = displayWidth)]
    fn display_width(this: &VideoFrame) -> u32;
    #[wasm_bindgen(method, getter, js_name = displayHeight)]
    fn display_height(this: &VideoFrame) -> u32;
    #[wasm_bindgen(method)]
    fn close(this: &VideoFrame);
}

const FRAME_MICROSECONDS: f64 = 16_667.0;

pub struct ScreenClientEvents {
    pub notice: Box<dyn Fn(ScreenNotice)>,
    pub painted: Box<dyn Fn()>,
    pub closed: Box<dyn Fn(Option<String>)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChunkKind {
    Key,
    Delta,
}

struct Screen {
    canvas: HtmlCanvasElement,
    context: Option<CanvasRenderingContext2d>,
    events: ScreenClientEvents,
    decoder: RefCell<Option<VideoDecoder>>,
    keyed: Cell<bool>,
    timestamp: Cell<f64>,
    rgba: RefCell<Option<Vec<u8>>>,
    painted: Cell<bool>,
    disposed: Cell<bool>,
}

impl Screen {
    fn receive(self: &Rc<Self>, bytes: &[u8]) -> Result<(), JsValue> {
        match decode_screen_frame(bytes) {
            Some(DecodedScreenFrame::Config { codec, description }) => self.configure(&codec, description),
            Some(DecodedScreenFrame::Key { data }) => self.decode(ChunkKind::Key, data),
            Some(DecodedScreenFrame::Delta { data }) => self.decode(ChunkKind::Delta, data),
            Some(DecodedScreenFrame::Jpeg { data }) => self.show_image("image/jpeg", data),
            Some(DecodedScreenFrame::Png { data }) => self.show_image("image/png", data),
            Some(DecodedScreenFrame::Rgb { width, height, pixels }) => self.show_pixels(width as u32, height as u32, pixels),
            None => Ok(()),
        }
    }

    fn configure(self: &Rc<Self>, codec: &str, description: &[u8]) -> Result<(), JsValue> {
        let mut decoder = self.decoder.borrow_mut();
        let open = match decoder.take().filter(|decoder| decoder.state() != "closed") {
            Some(open) => open,
            None => new_decoder(self)?,
        };
        self.keyed.set(false);
        let config = object([
            ("codec", codec.into()),
            ("description", Uint8Array::from(description).into()),
            ("optimizeForLatency", true.into()),
            ("hardwareAcceleration", "prefer-hardware".into()),
        ]);
        decoder.insert(open).configure(&config)
    }

    fn decode(&self, kind: ChunkKind, data: &[u8]) -> Result<(), JsValue> {
        let decoder = self.decoder.borrow();
        let Some(decoder) = decoder.as_ref().filter(|decoder| decoder.state() == "configured") else { return Ok(()) };
        if kind == ChunkKind::Key {
            self.keyed.set(true);
        }
        if !self.keyed.get() {
            return Ok(());
        }
        self.timestamp.set(self.timestamp.get() + FRAME_MICROSECONDS);
        let chunk = object([
            ("type", if kind == ChunkKind::Key { "key" } else { "delta" }.into()),
            ("timestamp", self.timestamp.get().into()),
            ("data", Uint8Array::from(data).into()),
        ]);
        if EncodedVideoChunk::new(&chunk).and_then(|chunk| decoder.decode(&chunk)).is_err() {
            self.keyed.set(false);
        }
        Ok(())
    }

    fn show_image(self: &Rc<Self>, kind: &str, data: &[u8]) -> Result<(), JsValue> {
        let options = BlobPropertyBag::new();
        options.set_type(kind);
        let blob = Blob::new_with_u8_array_sequence_and_options(&Array::of1(&Uint8Array::from(data)), &options)?;
        let decoding = window().create_image_bitmap_with_blob(&blob)?;
        let screen = self.clone();
        spawn_local(async move {
            let Ok(bitmap) = JsFuture::from(decoding).await else { return };
            let bitmap: ImageBitmap = bitmap.unchecked_into();
            if !screen.disposed.get() {
                screen.draw(&bitmap, bitmap.width(), bitmap.height());
            }
            bitmap.close();
        });
        Ok(())
    }

    fn show_pixels(&self, width: u32, height: u32, pixels: &[u8]) -> Result<(), JsValue> {
        let rgba = rgb_to_rgba(pixels, self.rgba.take());
        self.resize(width, height);
        if let Some(context) = &self.context {
            context.put_image_data(&ImageData::new_with_u8_clamped_array_and_sh(Clamped(&rgba), width, height)?, 0.0, 0.0)?;
        }
        self.rgba.replace(Some(rgba));
        self.mark_painted();
        Ok(())
    }

    fn draw(&self, image: &ImageBitmap, width: u32, height: u32) {
        self.resize(width, height);
        if let Some(context) = &self.context {
            let _ = context.draw_image_with_image_bitmap_and_dw_and_dh(image, 0.0, 0.0, f64::from(width), f64::from(height));
        }
        self.mark_painted();
    }

    fn resize(&self, width: u32, height: u32) {
        if self.canvas.width() != width {
            self.canvas.set_width(width);
        }
        if self.canvas.height() != height {
            self.canvas.set_height(height);
        }
    }

    fn mark_painted(&self) {
        if !self.painted.replace(true) {
            (self.events.painted)();
        }
    }
}

fn object<const N: usize>(members: [(&str, JsValue); N]) -> Object {
    let object = Object::new();
    for (name, value) in members {
        let _ = Reflect::set(&object, &name.into(), &value);
    }
    object
}

fn new_decoder(screen: &Rc<Screen>) -> Result<VideoDecoder, JsValue> {
    let shown: Weak<Screen> = Rc::downgrade(screen);
    let failed = shown.clone();
    let output = Closure::<dyn Fn(VideoFrame)>::new(move |frame: VideoFrame| {
        if let Some(screen) = shown.upgrade().filter(|screen| !screen.disposed.get()) {
            screen.draw(frame.unchecked_ref(), frame.display_width(), frame.display_height());
        }
        frame.close();
    });
    let error = Closure::<dyn Fn(JsValue)>::new(move |_| {
        if let Some(screen) = failed.upgrade() {
            screen.keyed.set(false);
        }
    });
    VideoDecoder::new(&object([("output", output.into_js_value()), ("error", error.into_js_value())]))
}

struct Connection {
    socket: WebSocket,
    screen: Rc<Screen>,
    _message: Closure<dyn Fn(MessageEvent)>,
    _closed: Closure<dyn Fn(CloseEvent)>,
}

#[derive(Clone)]
pub struct ScreenClient(Rc<Connection>);

impl PartialEq for ScreenClient {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl ScreenClient {
    pub fn new(socket: WebSocket, canvas: HtmlCanvasElement, events: ScreenClientEvents) -> Self {
        let options = object([("alpha", false.into()), ("desynchronized", true.into())]);
        let context = canvas.get_context_with_context_options("2d", &options).ok().flatten().map(JsCast::unchecked_into);
        let screen = Rc::new(Screen {
            canvas,
            context,
            events,
            decoder: RefCell::default(),
            keyed: Cell::new(false),
            timestamp: Cell::new(0.0),
            rgba: RefCell::default(),
            painted: Cell::new(false),
            disposed: Cell::new(false),
        });
        let heard = screen.clone();
        let message = Closure::<dyn Fn(MessageEvent)>::new(move |event: MessageEvent| {
            let data = event.data();
            if let Some(text) = data.as_string() {
                if let Some(notice) = json::parse(&text).and_then(|notice| serde_json::from_value(notice).ok()) {
                    (heard.events.notice)(notice);
                }
                return;
            }
            if let Err(error) = heard.receive(&Uint8Array::new(data.unchecked_ref::<ArrayBuffer>()).to_vec()) {
                console::error_1(&error);
            }
        });
        let left = screen.clone();
        let closed = Closure::<dyn Fn(CloseEvent)>::new(move |event: CloseEvent| {
            if !left.disposed.get() {
                (left.events.closed)(Some(event.reason()).filter(|reason| !reason.is_empty()));
            }
        });
        socket.set_onmessage(Some(message.as_ref().unchecked_ref()));
        socket.set_onclose(Some(closed.as_ref().unchecked_ref()));
        ScreenClient(Rc::new(Connection { socket, screen, _message: message, _closed: closed }))
    }

    pub fn send(&self, input: &ScreenInput) {
        if self.0.socket.ready_state() == WebSocket::OPEN {
            let _ = self.0.socket.send_with_str(&json::stringify(input));
        }
    }

    pub fn dispose(&self) {
        let Connection { socket, screen, .. } = &*self.0;
        screen.disposed.set(true);
        socket.set_onmessage(None);
        socket.set_onclose(None);
        let _ = socket.close();
        if let Some(decoder) = screen.decoder.take().filter(|decoder| decoder.state() != "closed") {
            let _ = decoder.close();
        }
    }
}
