use std::cell::RefCell;
use std::f64::consts::TAU;
use std::rc::{Rc, Weak};

use js_sys::JsString;
use shared_content::wiki::{
    DIMMED_ALPHA, EASE_KEEP, LABEL_GAP, LABEL_HOVER_SHIFT, LABEL_WRAP_WIDTH, Vec2, WikiForceLayout, WikiGraphSettings, arrow_alpha_at, ease, label_font_size,
    node_scale_at, text_alpha_at,
};
use shared_protocol::WikiGraphValue;
use ui_base::prelude::*;
use wasm_bindgen::prelude::*;
use web_sys::{Event, HtmlCanvasElement, HtmlElement, MediaQueryList, Performance, TextMetrics, Window};

use crate::graph_scene::{Bounds, FALLBACK_TINT, GraphKey, GraphScene, LinkView, NodeView, Palette, Shade, Tint, parse_color, wrap_label};

const BASE_FONT: f64 = 16.0;
const LINE_HEIGHT: f64 = 1.2;
const VISIBLE: f64 = 0.001;
const DEFAULT_FONT: &str = "sans-serif";
const DEFAULT_WEIGHT: &str = "400";

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(extends = js_sys::Object, js_name = CanvasRenderingContext2D)]
    type Paint;
    #[wasm_bindgen(method, js_name = setTransform)]
    fn set_transform(this: &Paint, a: f64, b: f64, c: f64, d: f64, e: f64, f: f64);
    #[wasm_bindgen(method, js_name = clearRect)]
    fn clear_rect(this: &Paint, x: f64, y: f64, width: f64, height: f64);
    #[wasm_bindgen(method, js_name = beginPath)]
    fn begin_path(this: &Paint);
    #[wasm_bindgen(method, js_name = closePath)]
    fn close_path(this: &Paint);
    #[wasm_bindgen(method, js_name = moveTo)]
    fn move_to(this: &Paint, x: f64, y: f64);
    #[wasm_bindgen(method, js_name = lineTo)]
    fn line_to(this: &Paint, x: f64, y: f64);
    #[wasm_bindgen(method)]
    fn arc(this: &Paint, x: f64, y: f64, radius: f64, from: f64, to: f64);
    #[wasm_bindgen(method)]
    fn stroke(this: &Paint);
    #[wasm_bindgen(method)]
    fn fill(this: &Paint);
    #[wasm_bindgen(method, js_name = fillText)]
    fn fill_text(this: &Paint, text: &JsString, x: f64, y: f64);
    #[wasm_bindgen(method, js_name = measureText)]
    fn measure_text(this: &Paint, text: &str) -> TextMetrics;
    #[wasm_bindgen(method, setter, js_name = globalAlpha)]
    fn set_global_alpha(this: &Paint, alpha: f64);
    #[wasm_bindgen(method, setter, js_name = lineWidth)]
    fn set_line_width(this: &Paint, width: f64);
    #[wasm_bindgen(method, setter, js_name = lineCap)]
    fn set_line_cap(this: &Paint, cap: &JsString);
    #[wasm_bindgen(method, setter, js_name = strokeStyle)]
    fn set_stroke_style(this: &Paint, style: &str);
    #[wasm_bindgen(method, setter, js_name = fillStyle)]
    fn set_fill_style(this: &Paint, style: &str);
    #[wasm_bindgen(method, setter, js_name = font)]
    fn set_font(this: &Paint, font: &JsString);
    #[wasm_bindgen(method, setter, js_name = textAlign)]
    fn set_text_align(this: &Paint, align: &JsString);
    #[wasm_bindgen(method, setter, js_name = textBaseline)]
    fn set_text_baseline(this: &Paint, baseline: &JsString);

    #[wasm_bindgen(extends = js_sys::Object, js_name = WheelEvent)]
    type Pointed;
    #[wasm_bindgen(method, getter, js_name = clientX)]
    fn client_x(this: &Pointed) -> f64;
    #[wasm_bindgen(method, getter, js_name = clientY)]
    fn client_y(this: &Pointed) -> f64;
    #[wasm_bindgen(method, getter)]
    fn button(this: &Pointed) -> i32;
    #[wasm_bindgen(method, getter, js_name = pointerId)]
    fn pointer_id(this: &Pointed) -> i32;
    #[wasm_bindgen(method, getter, js_name = deltaY)]
    fn delta_y(this: &Pointed) -> f64;
    #[wasm_bindgen(method, getter, js_name = deltaMode)]
    fn delta_mode(this: &Pointed) -> u32;
}

struct Words {
    butt: JsString,
    center: JsString,
    top: JsString,
}

struct Brush {
    context: Paint,
    words: Words,
    font: JsString,
    css: String,
}

impl Brush {
    fn stroke_with(&mut self, shade: Shade) {
        shade.write(&mut self.css);
        self.context.set_stroke_style(&self.css);
    }

    fn fill_with(&mut self, shade: Shade) {
        shade.write(&mut self.css);
        self.context.set_fill_style(&self.css);
    }
}

struct Inner {
    canvas: HtmlCanvasElement,
    window: Window,
    clock: Performance,
    reduced_motion: MediaQueryList,
    brush: Brush,
    palette: Option<Palette>,
    scene: GraphScene,
    shown: bool,
    raf: i32,
    on_frame: Closure<dyn FnMut(f64)>,
    listeners: Vec<Listener>,
}

#[derive(Clone)]
pub struct GraphRenderer(Rc<RefCell<Inner>>);

impl PartialEq for GraphRenderer {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl GraphRenderer {
    pub fn new(canvas: HtmlCanvasElement, settings: WikiGraphSettings, on_open: EventHandler<String>) -> Result<Self> {
        let context = canvas.get_context("2d").ok().flatten().ok_or_else(|| err!("{}", t!("Canvas 2D isn't available.")))?;
        let window = window();
        let clock = window.performance().ok_or_else(|| err!("performance is not available"))?;
        let reduced_motion = window.match_media("(prefers-reduced-motion: reduce)").ok().flatten().ok_or_else(|| err!("matchMedia is not available"))?;
        let words = Words { butt: "butt".into(), center: "center".into(), top: "top".into() };
        let brush = Brush { context: context.unchecked_into(), words, font: DEFAULT_FONT.into(), css: String::new() };
        let inner = Rc::new_cyclic(|weak: &Weak<RefCell<Inner>>| {
            let weak = weak.clone();
            let on_frame = Closure::<dyn FnMut(f64)>::new(move |now: f64| {
                if let Some(inner) = weak.upgrade() {
                    inner.borrow_mut().frame(now);
                }
            });
            RefCell::new(Inner {
                canvas,
                window,
                clock,
                reduced_motion,
                brush,
                palette: None,
                scene: GraphScene::new(settings),
                shown: false,
                raf: 0,
                on_frame,
                listeners: Vec::new(),
            })
        });
        let renderer = GraphRenderer(inner);
        renderer.attach(on_open);
        Ok(renderer)
    }

    fn attach(&self, on_open: EventHandler<String>) {
        let listeners = vec![
            self.listen("pointerdown", Inner::pointer_down),
            self.listen("pointermove", Inner::pointer_move),
            self.listen("pointercancel", |inner, _| inner.pointer_cancel()),
            self.listen("pointerleave", |inner, _| inner.pointer_leave()),
            self.listen("wheel", Inner::wheel),
            self.listen_with("pointerup", Inner::pointer_up, move |opened| {
                if let Some(id) = opened {
                    on_open.call(id);
                }
            }),
        ];
        self.0.borrow_mut().listeners = listeners;
    }

    fn listen(&self, event: &'static str, handle: impl Fn(&mut Inner, &Event) + 'static) -> Listener {
        self.listen_with(event, handle, |()| ())
    }

    fn listen_with<R>(&self, event: &'static str, handle: impl Fn(&mut Inner, &Event) -> R + 'static, then: impl Fn(R) + 'static) -> Listener {
        let weak = Rc::downgrade(&self.0);
        let options = ListenerOptions { capture: false, passive: Some(false) };
        let canvas = self.0.borrow().canvas.clone();
        listen(&canvas, event, options, move |event| {
            let Some(inner) = weak.upgrade() else { return };
            let result = handle(&mut inner.borrow_mut(), &event);
            then(result);
        })
    }

    pub fn destroy(&self) {
        let listeners = {
            let mut inner = self.0.borrow_mut();
            inner.shown = false;
            inner.stop();
            std::mem::take(&mut inner.listeners)
        };
        drop(listeners);
    }

    pub fn set_data(&self, data: &WikiGraphValue) {
        self.0.borrow_mut().set_data(data);
    }

    pub fn set_settings(&self, settings: WikiGraphSettings) {
        let mut inner = self.0.borrow_mut();
        inner.scene.set_settings(settings);
        inner.changed();
    }

    pub fn set_focus(&self, page_id: Option<&str>) {
        let mut inner = self.0.borrow_mut();
        inner.scene.set_focus(page_id);
        inner.changed();
    }

    pub fn set_shown(&self, shown: bool) {
        let mut inner = self.0.borrow_mut();
        if inner.shown == shown {
            return;
        }
        inner.shown = shown;
        if shown {
            inner.changed();
        } else {
            inner.stop();
            inner.scene.rest();
        }
    }

    pub fn resize(&self, css_width: f64, css_height: f64) {
        self.0.borrow_mut().resize(css_width, css_height);
    }

    pub fn refresh_palette(&self) {
        let mut inner = self.0.borrow_mut();
        inner.palette = None;
        inner.changed();
    }

    pub fn fit(&self) {
        let mut inner = self.0.borrow_mut();
        inner.scene.fit();
        inner.changed();
    }

    pub fn set_key(&self, key: GraphKey, down: bool) {
        let mut inner = self.0.borrow_mut();
        if inner.scene.set_key(key, down) {
            inner.changed();
        }
    }
}

impl Inner {
    fn changed(&mut self) {
        self.scene.wake();
        self.queue();
    }

    fn queue(&mut self) {
        if self.raf != 0 || !self.shown {
            return;
        }
        self.raf = self.window.request_animation_frame(self.on_frame.as_ref().unchecked_ref()).unwrap_or(0);
    }

    fn stop(&mut self) {
        if self.raf != 0 {
            let _ = self.window.cancel_animation_frame(self.raf);
            self.raf = 0;
        }
    }

    fn pixel_ratio(&self) -> f64 {
        let ratio = self.window.device_pixel_ratio();
        if ratio > 0.0 { ratio } else { 1.0 }
    }

    fn frame(&mut self, now: f64) {
        self.raf = 0;
        if !self.shown || self.scene.is_idle() {
            return;
        }
        if self.pixel_ratio() != self.scene.dpr {
            let rect = self.canvas.rect();
            self.resize(rect.width, rect.height);
        }
        self.scene.step(now, self.reduced_motion.matches());
        self.draw();
        if self.scene.drop_stale_hover() {
            self.sync_cursor();
        }
        self.scene.count_frame();
        self.queue();
    }

    fn set_data(&mut self, data: &WikiGraphValue) {
        if self.scene.holds(data) {
            self.scene.retitle(data);
        } else {
            let colors = self.colors();
            self.scene.set_data(data, &colors);
        }
        self.changed();
    }

    fn resize(&mut self, css_width: f64, css_height: f64) {
        let dpr = self.pixel_ratio();
        let width = jskit::num::round(css_width * dpr).max(1.0);
        let height = jskit::num::round(css_height * dpr).max(1.0);
        if !self.scene.resize_to(width, height, dpr) {
            return;
        }
        self.canvas.set_width(width as u32);
        self.canvas.set_height(height as u32);
        self.changed();
        if self.shown {
            self.draw();
        }
    }

    fn colors(&mut self) -> Palette {
        if let Some(palette) = self.palette {
            return palette;
        }
        let palette = self.read_palette();
        self.palette = Some(palette);
        palette
    }

    fn read_palette(&mut self) -> Palette {
        let probe = document().create_element("span").ok().and_then(|probe| probe.dyn_into::<HtmlElement>().ok());
        let parent = self.canvas.parent_element().or_else(|| document().body().map(Into::into));
        if let (Some(probe), Some(parent)) = (&probe, &parent) {
            probe.set_style("display", "none");
            let _ = parent.append_child(probe);
        }
        let computed = |element: &HtmlElement| self.window.get_computed_style(element).ok().flatten();
        let read = |token: &str, alpha: f64| {
            let color = probe.as_ref().and_then(|probe| {
                probe.set_style("color", token);
                computed(probe)?.get_property_value("color").ok()
            });
            let tint = color.as_deref().and_then(parse_color).unwrap_or(FALLBACK_TINT);
            Tint { a: tint.a * alpha, ..tint }
        };
        let palette = Palette {
            fill: read("var(--color-ink-secondary)", 1.0),
            fill_focused: read("var(--color-accent-text)", 1.0),
            fill_unresolved: read("var(--color-ink-tertiary)", 1.0),
            fill_highlight: read("var(--color-accent)", 1.0),
            line: read("var(--color-hairline)", 1.0),
            line_highlight: read("var(--color-accent)", 1.0),
            text: read("var(--color-ink)", 1.0),
            arrow: read("var(--color-ink)", 0.5),
            circle: read("var(--color-accent)", 1.0),
        };
        if let Some(probe) = &probe {
            probe.remove();
        }
        let style = computed(&self.canvas);
        let property = |name: &str, fallback: &str| {
            style.as_ref().and_then(|style| style.get_property_value(name).ok()).filter(|value| !value.is_empty()).unwrap_or_else(|| fallback.to_owned())
        };
        self.brush.font = format!("{} {BASE_FONT}px {}", property("font-weight", DEFAULT_WEIGHT), property("font-family", DEFAULT_FONT)).into();
        for node in &mut self.scene.nodes {
            node.lines = None;
        }
        palette
    }

    fn draw(&mut self) {
        let context = &self.brush.context;
        context.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
        context.set_global_alpha(1.0);
        context.clear_rect(0.0, 0.0, self.scene.width, self.scene.height);
        if self.scene.layout.is_none() || self.scene.nodes.is_empty() {
            return;
        }
        let colors = self.colors();
        let highlight = self.scene.highlighted();
        self.scene.mark_related(highlight);
        let bounds = self.scene.bounds();
        let GraphScene { layout: Some(layout), nodes, links, related, settings, focus_index, scale, pan, .. } = &mut self.scene else { return };
        let mut drawing = Drawing {
            brush: &mut self.brush,
            colors: &colors,
            layout,
            nodes,
            links,
            related,
            settings,
            focus_index: *focus_index,
            highlight,
            scale: *scale,
            pan: *pan,
            node_scale: node_scale_at(*scale),
            reach: settings.line_size_multiplier.0 / *scale,
            bounds,
        };
        drawing.links();
        drawing.nodes();
        if drawing.settings.show_arrow {
            drawing.arrows();
        }
        drawing.ring();
        drawing.labels();
        let context = &self.brush.context;
        context.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
        context.set_global_alpha(1.0);
    }

    fn point(&self, event: &Pointed) -> Vec2 {
        let rect = self.canvas.rect();
        Vec2 { x: (event.client_x() - rect.left) * self.scene.dpr, y: (event.client_y() - rect.top) * self.scene.dpr }
    }

    fn sync_cursor(&self) {
        self.canvas.set_style("cursor", self.scene.cursor());
    }

    fn pointer_down(&mut self, event: &Event) {
        let event = event.unchecked_ref::<Pointed>();
        if event.button() != 0 {
            return;
        }
        let point = self.point(event);
        let _ = self.canvas.set_pointer_capture(event.pointer_id());
        self.scene.pointer_down(point, self.clock.now());
        self.sync_cursor();
        self.changed();
    }

    fn pointer_move(&mut self, event: &Event) {
        let point = self.point(event.unchecked_ref());
        let pressed = self.scene.is_pressed();
        if !self.scene.pointer_move(point, self.clock.now()) {
            return;
        }
        if !pressed {
            self.sync_cursor();
        }
        self.changed();
    }

    fn pointer_up(&mut self, event: &Event) -> Option<String> {
        let event = event.unchecked_ref::<Pointed>();
        let pointer = event.pointer_id();
        if self.canvas.has_pointer_capture(pointer) {
            let _ = self.canvas.release_pointer_capture(pointer);
        }
        let point = self.point(event);
        let opened = self.scene.pointer_up(point, self.clock.now(), self.reduced_motion.matches());
        self.sync_cursor();
        self.changed();
        opened
    }

    fn pointer_cancel(&mut self) {
        self.scene.pointer_cancel();
        self.sync_cursor();
        self.changed();
    }

    fn pointer_leave(&mut self) {
        if self.scene.pointer_leave() {
            self.sync_cursor();
            self.changed();
        }
    }

    fn wheel(&mut self, event: &Event) {
        event.prevent_default();
        let event = event.unchecked_ref::<Pointed>();
        let point = self.point(event);
        self.scene.wheel(point, event.delta_y(), event.delta_mode());
        self.changed();
    }
}

struct Drawing<'a> {
    brush: &'a mut Brush,
    colors: &'a Palette,
    layout: &'a WikiForceLayout,
    nodes: &'a mut [NodeView],
    links: &'a mut [LinkView],
    related: &'a [bool],
    settings: &'a WikiGraphSettings,
    focus_index: Option<usize>,
    highlight: Option<usize>,
    scale: f64,
    pan: Vec2,
    node_scale: f64,
    reach: f64,
    bounds: Bounds,
}

impl Drawing<'_> {
    fn links(&mut self) {
        let (xs, ys) = (self.layout.xs(), self.layout.ys());
        let arrow_goal = arrow_alpha_at(self.scale) * self.colors.arrow.a;
        self.brush.context.set_line_width(self.settings.line_size_multiplier.0);
        self.brush.context.set_line_cap(&self.brush.words.butt);
        let mut shade = None;
        for link in self.links.iter_mut() {
            let attached = self.highlight.is_some_and(|highlight| link.source == highlight || link.target == highlight);
            let strength = if self.highlight.is_some() && !attached { DIMMED_ALPHA } else { 1.0 };
            let goal = if attached { self.colors.line_highlight } else { self.colors.line };
            link.alpha = ease(link.alpha, strength * goal.a, EASE_KEEP);
            link.arrow = ease(link.arrow, strength * arrow_goal, EASE_KEEP);
            link.r = ease(link.r, goal.r, EASE_KEEP);
            link.g = ease(link.g, goal.g, EASE_KEEP);
            link.b = ease(link.b, goal.b, EASE_KEEP);
            let from = Vec2 { x: xs[link.source], y: ys[link.source] };
            let to = Vec2 { x: xs[link.target], y: ys[link.target] };
            if self.bounds.misses_segment(from, to, self.reach) {
                continue;
            }
            let dx = to.x - from.x;
            let dy = to.y - from.y;
            let length = (dx * dx + dy * dy).sqrt();
            let start = self.nodes[link.source].size * self.node_scale;
            let span = length - start - self.nodes[link.target].size * self.node_scale;
            if span <= 0.0 || length == 0.0 {
                continue;
            }
            let next = Some(Shade::new(link.r, link.g, link.b, link.alpha));
            if next != shade {
                if shade.is_some() {
                    self.brush.context.stroke();
                }
                self.brush.context.begin_path();
                if let Some(next) = next {
                    self.brush.stroke_with(next);
                }
                shade = next;
            }
            let ux = dx / length;
            let uy = dy / length;
            let end = start + span;
            let context = &self.brush.context;
            context.move_to(self.pan.x + (from.x + ux * start) * self.scale, self.pan.y + (from.y + uy * start) * self.scale);
            context.line_to(self.pan.x + (from.x + ux * end) * self.scale, self.pan.y + (from.y + uy * end) * self.scale);
        }
        if shade.is_some() {
            self.brush.context.stroke();
        }
    }

    fn fill_of(&self, index: usize) -> Tint {
        if Some(index) == self.highlight {
            self.colors.fill_highlight
        } else if Some(index) == self.focus_index && self.colors.fill_focused.a > 0.0 {
            self.colors.fill_focused
        } else if self.nodes[index].page {
            self.colors.fill
        } else {
            self.colors.fill_unresolved
        }
    }

    fn nodes(&mut self) {
        let (xs, ys) = (self.layout.xs(), self.layout.ys());
        let grow = self.node_scale * self.scale;
        let mut shade = None;
        for index in 0..self.nodes.len() {
            let goal = self.fill_of(index);
            let pointed = Some(index) == self.highlight;
            let lit = self.highlight.is_none() || pointed || self.related[index];
            let node = &mut self.nodes[index];
            node.fade = ease(node.fade, if lit { 1.0 } else { DIMMED_ALPHA }, EASE_KEEP);
            node.r = ease(node.r, goal.r, EASE_KEEP);
            node.g = ease(node.g, goal.g, EASE_KEEP);
            node.b = ease(node.b, goal.b, EASE_KEEP);
            let shift = if pointed { LABEL_HOVER_SHIFT } else { 0.0 };
            node.move_text = if node.text_shown { ease(node.move_text, shift, EASE_KEEP) } else { shift };
            let (x, y) = (xs[index], ys[index]);
            if self.bounds.misses_circle(x, y, node.size * self.node_scale) {
                continue;
            }
            let next = Some(Shade::new(node.r, node.g, node.b, node.fade * goal.a));
            let radius = node.size * grow;
            if next != shade {
                if shade.is_some() {
                    self.brush.context.fill();
                }
                self.brush.context.begin_path();
                if let Some(next) = next {
                    self.brush.fill_with(next);
                }
                shade = next;
            }
            let cx = self.pan.x + x * self.scale;
            let cy = self.pan.y + y * self.scale;
            self.brush.context.move_to(cx + radius, cy);
            self.brush.context.arc(cx, cy, radius, 0.0, TAU);
        }
        if shade.is_some() {
            self.brush.context.fill();
        }
    }

    fn arrows(&mut self) {
        let (xs, ys) = (self.layout.xs(), self.layout.ys());
        let unit = 2.0 * self.settings.line_size_multiplier.0.sqrt();
        let mut shade = None;
        for link in self.links.iter() {
            if link.arrow <= VISIBLE {
                continue;
            }
            let from = Vec2 { x: xs[link.source], y: ys[link.source] };
            let to = Vec2 { x: xs[link.target], y: ys[link.target] };
            if self.bounds.misses_segment(from, to, self.reach) {
                continue;
            }
            let dx = to.x - from.x;
            let dy = to.y - from.y;
            let length = (dx * dx + dy * dy).sqrt();
            if length <= self.reach {
                continue;
            }
            let along = Vec2 { x: dx / length, y: dy / length };
            let next = Shade::of(self.colors.arrow, link.arrow);
            if shade != Some(next) {
                self.brush.fill_with(next);
                shade = Some(next);
            }
            self.brush.context.begin_path();
            self.head(to, self.nodes[link.target].size * self.node_scale, along, unit);
            if link.mutual {
                self.head(from, self.nodes[link.source].size * self.node_scale, Vec2 { x: -along.x, y: -along.y }, unit);
            }
            self.brush.context.fill();
        }
    }

    fn head(&self, at: Vec2, radius: f64, along: Vec2, unit: f64) {
        let context = &self.brush.context;
        let x = self.pan.x + (at.x - along.x * (radius + 1.0)) * self.scale;
        let y = self.pan.y + (at.y - along.y * (radius + 1.0)) * self.scale;
        context.move_to(x, y);
        context.line_to(x + (-4.0 * along.x + 2.0 * along.y) * unit, y + (-4.0 * along.y - 2.0 * along.x) * unit);
        context.line_to(x - 3.0 * along.x * unit, y - 3.0 * along.y * unit);
        context.line_to(x + (-4.0 * along.x - 2.0 * along.y) * unit, y + (-4.0 * along.y + 2.0 * along.x) * unit);
        context.close_path();
    }

    fn ring(&mut self) {
        let Some(highlight) = self.highlight else { return };
        let grow = self.node_scale * self.scale;
        let ring = (1.0 / self.scale / self.node_scale).max(1.0);
        let x = self.pan.x + self.layout.xs()[highlight] * self.scale;
        let y = self.pan.y + self.layout.ys()[highlight] * self.scale;
        self.brush.context.begin_path();
        self.brush.context.set_line_width(ring * grow);
        self.brush.stroke_with(Shade::of(self.colors.circle, self.colors.circle.a));
        self.brush.context.arc(x, y, (self.nodes[highlight].size + ring / 2.0) * grow, 0.0, TAU);
        self.brush.context.stroke();
    }

    fn labels(&mut self) {
        let (xs, ys) = (self.layout.xs(), self.layout.ys());
        let zoom_alpha = text_alpha_at(self.scale, self.settings.text_fade_multiplier.0);
        self.brush.fill_with(Shade::of(self.colors.text, 1.0));
        let context = &self.brush.context;
        context.set_font(&self.brush.font);
        context.set_text_align(&self.brush.words.center);
        context.set_text_baseline(&self.brush.words.top);
        for (index, node) in self.nodes.iter_mut().enumerate() {
            let pointed = Some(index) == self.highlight;
            let alpha = if pointed { 1.0 } else { zoom_alpha * node.fade } * self.colors.text.a;
            let (x, y) = (xs[index], ys[index]);
            node.text_shown = alpha > VISIBLE && (pointed || !self.bounds.misses_label(x, y));
            if !node.text_shown {
                continue;
            }
            let font = label_font_size(node.size);
            let measure = |text: &str| context.measure_text(text).width();
            if node.wrap_font != font {
                node.lines = None;
                node.wrap_font = font;
            }
            let lines = node.lines.get_or_insert_with(|| {
                let lines = wrap_label(&node.title, (LABEL_WRAP_WIDTH * BASE_FONT) / font, measure);
                lines.into_iter().map(JsString::from).collect()
            });
            let text_scale = if pointed && self.scale < 1.0 { 1.0 / self.scale } else { self.node_scale };
            let zoom = (font * text_scale * self.scale) / BASE_FONT;
            let top = self.pan.y + (y + (node.size + LABEL_GAP) * self.node_scale) * self.scale + node.move_text;
            context.set_transform(zoom, 0.0, 0.0, zoom, self.pan.x + x * self.scale, top);
            context.set_global_alpha(alpha);
            for (line, text) in lines.iter().enumerate() {
                context.fill_text(text, 0.0, line as f64 * BASE_FONT * LINE_HEIGHT);
            }
        }
    }
}
