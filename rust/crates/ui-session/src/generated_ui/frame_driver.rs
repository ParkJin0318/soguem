use std::cell::RefCell;
use std::rc::Rc;

use jskit::text;
use serde_json::{Value, json};
use shared_base::t;
use shared_session::{GeneratedUIContent, clamp_frame_height, preview_body, preview_styles};

use super::frame_document::{FinalDocumentInput, FrameKind, FrameMessage, final_document, preview_css, preview_document};

jskit::string_enum! {
    pub enum FrameStage { None = "none", Preview = "preview", Final = "final" }
}

#[derive(Clone, Debug, PartialEq)]
pub enum FrameEvent {
    Resize { height: i64 },
    Call { id: String, name: String, args: Value },
    Error { message: String },
}

struct DriverState {
    loader_ready: bool,
    stage: FrameStage,
    runtime_ready: bool,
    last_preview: String,
    functions_run: bool,
    expressions_run: usize,
    content: Option<Rc<GeneratedUIContent>>,
    theme_css: Rc<str>,
    theme_in_document: Rc<str>,
}

pub struct FrameDriver {
    post: Box<dyn Fn(Value)>,
    state: RefCell<DriverState>,
}

const ERROR_LENGTH: i64 = 500;
const PREVIEW_TAIL: i64 = 64;

impl FrameDriver {
    pub fn new(post: impl Fn(Value) + 'static) -> Rc<Self> {
        Rc::new(FrameDriver {
            post: Box::new(post),
            state: RefCell::new(DriverState {
                loader_ready: false,
                stage: FrameStage::None,
                runtime_ready: false,
                last_preview: String::new(),
                functions_run: false,
                expressions_run: 0,
                content: None,
                theme_css: "".into(),
                theme_in_document: "".into(),
            }),
        })
    }

    pub fn current_stage(&self) -> FrameStage {
        self.state.borrow().stage
    }

    pub fn is_settled(&self) -> bool {
        let state = self.state.borrow();
        state.content.as_ref().is_some_and(|content| {
            !content.generating
                && state.stage == FrameStage::Final
                && state.runtime_ready
                && state.functions_run
                && state.expressions_run >= content.js_expressions.len()
        })
    }

    pub fn update(&self, content: impl Into<Rc<GeneratedUIContent>>, theme_css: impl Into<Rc<str>>) {
        {
            let mut state = self.state.borrow_mut();
            state.content = Some(content.into());
            state.theme_css = theme_css.into();
        }
        self.sync();
    }

    pub fn receive(&self, data: &Value) -> Option<FrameEvent> {
        let message = data.as_object()?;
        let text_of = |name: &str| message.get(name).and_then(Value::as_str);
        match FrameMessage::parse(text_of("type")?)? {
            FrameMessage::Loader => {
                {
                    let mut state = self.state.borrow_mut();
                    state.loader_ready = true;
                    state.stage = FrameStage::None;
                    state.runtime_ready = false;
                    state.last_preview.clear();
                    state.functions_run = false;
                    state.expressions_run = 0;
                    state.theme_in_document = "".into();
                }
                self.sync();
                None
            }
            FrameMessage::Ready => {
                if text_of("kind") != Some(self.current_stage().as_str()) {
                    return None;
                }
                self.state.borrow_mut().runtime_ready = true;
                self.sync();
                None
            }
            FrameMessage::Resize => clamp_frame_height(message.get("height")).map(|height| FrameEvent::Resize { height }),
            FrameMessage::Call => Some(FrameEvent::Call {
                id: text_of("id")?.to_owned(),
                name: text_of("name")?.to_owned(),
                args: message.get("args").cloned().unwrap_or_default(),
            }),
            FrameMessage::Error => Some(FrameEvent::Error {
                message: text_of("message").map_or_else(|| t!("Script error"), |message| text::slice(message, 0, ERROR_LENGTH).to_owned()),
            }),
            FrameMessage::Document | FrameMessage::Preview | FrameMessage::Run | FrameMessage::Reply | FrameMessage::Theme => None,
        }
    }

    pub fn reply(&self, id: &str, result: Result<Value, String>) {
        (self.post)(match result {
            Ok(value) => json!({ "type": FrameMessage::Reply, "id": id, "ok": true, "value": value }),
            Err(error) => json!({ "type": FrameMessage::Reply, "id": id, "ok": false, "error": error }),
        });
    }

    fn sync(&self) {
        let posts = self.state.borrow_mut().sync();
        for message in posts {
            (self.post)(message);
        }
    }
}

impl DriverState {
    fn write(&mut self, kind: FrameKind, html: String) -> Value {
        self.stage = match kind {
            FrameKind::Preview => FrameStage::Preview,
            FrameKind::Final => FrameStage::Final,
        };
        self.runtime_ready = false;
        self.theme_in_document = self.theme_css.clone();
        json!({ "type": FrameMessage::Document, "html": html })
    }

    fn theme_change(&mut self) -> Option<Value> {
        if self.theme_css == self.theme_in_document {
            return None;
        }
        self.theme_in_document = self.theme_css.clone();
        Some(json!({ "type": FrameMessage::Theme, "css": &*self.theme_css }))
    }

    fn sync(&mut self) -> Vec<Value> {
        let Some(content) = self.content.clone().filter(|_| self.loader_ready) else { return Vec::new() };
        if content.html_complete { self.sync_final(&content) } else { self.sync_preview(&content) }
    }

    fn sync_preview(&mut self, content: &GeneratedUIContent) -> Vec<Value> {
        if !content.css_complete {
            return Vec::new();
        }
        if self.stage == FrameStage::None {
            let html = preview_document(&self.theme_css);
            return vec![self.write(FrameKind::Preview, html)];
        }
        if self.stage != FrameStage::Preview || !self.runtime_ready {
            return Vec::new();
        }
        let mut posts = Vec::from_iter(self.theme_change());
        let css = preview_css(&content.css, &preview_styles(&content.html));
        let body = preview_body(&content.html);
        let key = format!("{}:{}:{}", text::len(&css), text::len(&body), text::slice_from(&body, -PREVIEW_TAIL));
        if key != self.last_preview {
            self.last_preview = key;
            posts.push(json!({ "type": FrameMessage::Preview, "css": css, "body": body }));
        }
        posts
    }

    fn sync_final(&mut self, content: &GeneratedUIContent) -> Vec<Value> {
        if self.stage != FrameStage::Final {
            self.functions_run = false;
            self.expressions_run = 0;
            let html = final_document(FinalDocumentInput { html: &content.html, css: &content.css, theme_css: &self.theme_css });
            return vec![self.write(FrameKind::Final, html)];
        }
        if !self.runtime_ready {
            return Vec::new();
        }
        let mut posts = Vec::from_iter(self.theme_change());
        if !self.functions_run {
            if !content.js_functions_complete {
                return posts;
            }
            self.functions_run = true;
            if !content.js_functions.is_empty() {
                posts.push(json!({ "type": FrameMessage::Run, "code": content.js_functions }));
            }
        }
        for code in content.js_expressions.iter().skip(self.expressions_run) {
            posts.push(json!({ "type": FrameMessage::Run, "code": code }));
        }
        self.expressions_run = self.expressions_run.max(content.js_expressions.len());
        posts
    }
}
