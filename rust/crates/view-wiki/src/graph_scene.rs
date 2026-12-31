use std::collections::HashMap;
use std::fmt::Write;

use js_sys::JsString;
use jskit::text::is_space;
use shared_content::wiki::{
    DIMMED_ALPHA, EASE_KEEP, REHEAT_ALPHA, Vec2, WikiForceLayout, WikiForceLayoutOptions, WikiGraphSettings, ZOOM_KEEP, clamp_scale, ease, forces_of,
    node_scale_at, node_size, node_weights, wheel_zoom_factor,
};
use shared_protocol::{WikiGraphNodeKind, WikiGraphValue};

const FRAME_MS: f64 = 1000.0 / 60.0;
const IDLE_FRAMES: u32 = 60;
const MIN_HIT_RADIUS: f64 = 6.0;
const CLICK_SLOP2: f64 = 25.0;
const FIT_MARGIN: f64 = 1.15;
const REDUCED_STEPS: u32 = 40;
const MAX_STEPS: f64 = 4.0;
const DRAG_KEEP: f64 = 0.8;
const REST_MS: f64 = 100.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tint {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

pub(crate) const FALLBACK_TINT: Tint = Tint { r: 136.0, g: 136.0, b: 136.0, a: 1.0 };

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Palette {
    pub fill: Tint,
    pub fill_focused: Tint,
    pub fill_unresolved: Tint,
    pub fill_highlight: Tint,
    pub line: Tint,
    pub line_highlight: Tint,
    pub text: Tint,
    pub arrow: Tint,
    pub circle: Tint,
}

#[derive(Clone, Debug)]
pub(crate) struct NodeView {
    pub id: String,
    pub title: String,
    pub page: bool,
    pub weight: f64,
    pub size: f64,
    pub fade: f64,
    pub move_text: f64,
    pub text_shown: bool,
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub lines: Option<Vec<JsString>>,
    pub wrap_font: f64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LinkView {
    pub source: usize,
    pub target: usize,
    pub mutual: bool,
    pub alpha: f64,
    pub arrow: f64,
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Press {
    Node { index: usize, start: Vec2, click: bool },
    Pan { base: Vec2, start: Vec2 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphKey {
    Up,
    Down,
    Left,
    Right,
    ZoomIn,
    ZoomOut,
    Shift,
}

const KEY_COUNT: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bounds {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl Bounds {
    pub fn misses_segment(&self, from: Vec2, to: Vec2, reach: f64) -> bool {
        from.x.max(to.x) + reach < self.left
            || from.x.min(to.x) - reach > self.right
            || from.y.max(to.y) + reach < self.top
            || from.y.min(to.y) - reach > self.bottom
    }

    pub fn misses_circle(&self, x: f64, y: f64, radius: f64) -> bool {
        x + radius + 1.0 < self.left || x - radius - 1.0 > self.right || y + radius + 1.0 < self.top || y - radius - 1.0 > self.bottom
    }

    pub fn misses_label(&self, x: f64, y: f64) -> bool {
        x + 300.0 < self.left || x - 300.0 > self.right || y + 200.0 < self.top || y > self.bottom
    }
}

pub(crate) struct GraphScene {
    pub layout: Option<WikiForceLayout>,
    pub nodes: Vec<NodeView>,
    pub links: Vec<LinkView>,
    pub related: Vec<bool>,
    pub settings: WikiGraphSettings,
    pub focus_index: Option<usize>,
    pub dpr: f64,
    pub width: f64,
    pub height: f64,
    pub scale: f64,
    pub pan: Vec2,
    loaded: bool,
    neighbors: Vec<Vec<usize>>,
    related_of: Option<usize>,
    focus_id: Option<String>,
    target_scale: f64,
    velocity: Vec2,
    zoom_center: Vec2,
    adjusted: bool,
    hover: Option<usize>,
    press: Option<Press>,
    mouse: Option<Vec2>,
    move_interval: f64,
    last_move: f64,
    keys: [bool; KEY_COUNT],
    idle_frames: u32,
    last_frame: f64,
    tick_budget: f64,
}

const ORIGIN: Vec2 = Vec2 { x: 0.0, y: 0.0 };

impl GraphScene {
    pub fn new(settings: WikiGraphSettings) -> Self {
        GraphScene {
            layout: None,
            nodes: Vec::new(),
            links: Vec::new(),
            related: Vec::new(),
            settings,
            focus_index: None,
            dpr: 1.0,
            width: 0.0,
            height: 0.0,
            scale: 1.0,
            pan: ORIGIN,
            loaded: false,
            neighbors: Vec::new(),
            related_of: None,
            focus_id: None,
            target_scale: 1.0,
            velocity: ORIGIN,
            zoom_center: ORIGIN,
            adjusted: false,
            hover: None,
            press: None,
            mouse: None,
            move_interval: 0.0,
            last_move: 0.0,
            keys: [false; KEY_COUNT],
            idle_frames: 0,
            last_frame: 0.0,
            tick_budget: 0.0,
        }
    }

    pub fn holds(&self, data: &WikiGraphValue) -> bool {
        self.loaded
            && self.nodes.len() == data.nodes.len()
            && self.nodes.iter().zip(&data.nodes).all(|(view, node)| view.id == node.id && view.page == (node.kind == WikiGraphNodeKind::Page))
            && self.links.iter().map(|link| (link.source, link.target, link.mutual)).eq(known_edges(data))
    }

    pub fn retitle(&mut self, data: &WikiGraphValue) {
        for (view, node) in self.nodes.iter_mut().zip(&data.nodes) {
            if view.title != node.title {
                view.title.clone_from(&node.title);
                view.lines = None;
            }
        }
    }

    pub fn set_data(&mut self, data: &WikiGraphValue, colors: &Palette) {
        self.loaded = true;
        let old_nodes = std::mem::take(&mut self.nodes);
        let old_links = std::mem::take(&mut self.links);
        let before: HashMap<&str, usize> = old_nodes.iter().enumerate().map(|(index, node)| (node.id.as_str(), index)).collect();
        let after: HashMap<&str, usize> = data.nodes.iter().enumerate().map(|(index, node)| (node.id.as_str(), index)).collect();
        let moved = |index: usize| old_nodes.get(index).and_then(|node| after.get(node.id.as_str())).copied();
        let weights = node_weights(data.nodes.len(), &data.edges);
        let base = colors.fill;
        let mut carried = Vec::with_capacity(data.nodes.len());
        self.nodes = data
            .nodes
            .iter()
            .zip(&weights)
            .map(|(node, weight)| {
                let from = before.get(node.id.as_str()).copied();
                let old = from.map(|from| &old_nodes[from]);
                carried.push(from.zip(self.layout.as_ref()).map(|(from, layout)| Vec2 { x: layout.xs()[from], y: layout.ys()[from] }));
                NodeView {
                    id: node.id.clone(),
                    title: node.title.clone(),
                    page: node.kind == WikiGraphNodeKind::Page,
                    weight: *weight,
                    size: node_size(*weight, self.settings.node_size_multiplier.0),
                    fade: old.map_or(0.0, |old| old.fade),
                    move_text: old.map_or(0.0, |old| old.move_text),
                    text_shown: old.is_some_and(|old| old.text_shown),
                    r: old.map_or(base.r, |old| old.r),
                    g: old.map_or(base.g, |old| old.g),
                    b: old.map_or(base.b, |old| old.b),
                    lines: old.filter(|old| old.title == node.title).and_then(|old| old.lines.clone()),
                    wrap_font: old.map_or(0.0, |old| old.wrap_font),
                }
            })
            .collect();
        let line = colors.line;
        let previous: HashMap<(&str, &str), &LinkView> =
            old_links.iter().map(|link| ((old_nodes[link.source].id.as_str(), old_nodes[link.target].id.as_str()), link)).collect();
        self.neighbors = vec![Vec::new(); data.nodes.len()];
        self.links = known_edges(data)
            .map(|(source, target, mutual)| {
                self.neighbors[source].push(target);
                self.neighbors[target].push(source);
                let old = previous.get(&(data.nodes[source].id.as_str(), data.nodes[target].id.as_str()));
                LinkView {
                    source,
                    target,
                    mutual,
                    alpha: old.map_or(DIMMED_ALPHA * line.a, |old| old.alpha),
                    arrow: old.map_or(0.0, |old| old.arrow),
                    r: old.map_or(line.r, |old| old.r),
                    g: old.map_or(line.g, |old| old.g),
                    b: old.map_or(line.b, |old| old.b),
                }
            })
            .collect();
        self.related = vec![false; data.nodes.len()];
        self.related_of = None;

        let old_alpha = self.layout.as_ref().map(WikiForceLayout::alpha).filter(|_| !old_nodes.is_empty());
        let mut options = WikiForceLayoutOptions { forces: Some(forces_of(&self.settings)), ..Default::default() };
        if let Some(alpha) = old_alpha {
            options.positions = Some(carried);
            options.alpha = Some(alpha.max(REHEAT_ALPHA));
        }
        self.layout = Some(WikiForceLayout::new(data.nodes.len(), &data.edges, options));
        self.tick_budget = 0.0;
        self.hover = self.hover.and_then(moved);
        if let Some(Press::Node { index, start, click }) = self.press {
            self.press = moved(index).map(|index| Press::Node { index, start, click });
        }
        self.focus_index = self.focus_id.as_deref().and_then(|id| after.get(id)).copied();
        if old_alpha.is_none() {
            self.adjusted = false;
        }
        if !self.adjusted {
            self.fit_now();
        }
    }

    pub fn set_settings(&mut self, settings: WikiGraphSettings) {
        let previous = std::mem::replace(&mut self.settings, settings);
        let multiplier = self.settings.node_size_multiplier.0;
        if previous.node_size_multiplier.0 != multiplier {
            for node in &mut self.nodes {
                node.size = node_size(node.weight, multiplier);
            }
        }
        let forces = forces_of(&self.settings);
        if let Some(layout) = self.layout.as_mut().filter(|_| forces != forces_of(&previous)) {
            layout.set_forces(forces);
            layout.reheat(REHEAT_ALPHA);
        }
    }

    pub fn set_focus(&mut self, page_id: Option<&str>) {
        self.focus_id = page_id.map(str::to_owned);
        self.focus_index = page_id.and_then(|id| self.nodes.iter().position(|node| node.id == id));
    }

    pub fn rest(&mut self) {
        self.release();
        self.hover = None;
        self.mouse = None;
        self.velocity = ORIGIN;
        self.keys = [false; KEY_COUNT];
    }

    pub fn resize_to(&mut self, width: f64, height: f64, dpr: f64) -> bool {
        if width == self.width && height == self.height && dpr == self.dpr {
            return false;
        }
        self.pan.x += (width - self.width) / 2.0;
        self.pan.y += (height - self.height) / 2.0;
        self.dpr = dpr;
        self.width = width;
        self.height = height;
        if !self.adjusted {
            self.fit_now();
        }
        true
    }

    pub fn fit(&mut self) {
        self.adjusted = false;
        self.velocity = ORIGIN;
        self.fit_now();
    }

    fn fit_now(&mut self) {
        let Some(layout) = &self.layout else { return };
        if self.nodes.is_empty() || self.width <= 0.0 || self.height <= 0.0 {
            return;
        }
        let (min_x, max_x) = extent(layout.xs());
        let (min_y, max_y) = extent(layout.ys());
        let span_x = (max_x - min_x).max(1.0) * FIT_MARGIN;
        let span_y = (max_y - min_y).max(1.0) * FIT_MARGIN;
        let scale = clamp_scale((self.width / span_x).min(self.height / span_y).min(1.0));
        self.scale = scale;
        self.target_scale = scale;
        self.pan.x = self.width / 2.0 - ((min_x + max_x) / 2.0) * scale;
        self.pan.y = self.height / 2.0 - ((min_y + max_y) / 2.0) * scale;
    }

    pub fn set_key(&mut self, key: GraphKey, down: bool) -> bool {
        let held = &mut self.keys[key as usize];
        if *held == down {
            return false;
        }
        *held = down;
        true
    }

    fn held(&self, key: GraphKey) -> bool {
        self.keys[key as usize]
    }

    pub fn wake(&mut self) {
        self.idle_frames = 0;
    }

    pub fn is_idle(&self) -> bool {
        self.idle_frames > IDLE_FRAMES
    }

    pub fn count_frame(&mut self) {
        self.idle_frames += 1;
    }

    pub fn step(&mut self, now: f64, reduced: bool) {
        self.simulate(now, reduced);
        self.glide();
        self.update_zoom(reduced);
    }

    fn simulate(&mut self, now: f64, reduced: bool) {
        let elapsed = if self.last_frame == 0.0 { FRAME_MS } else { (now - self.last_frame).min(FRAME_MS * 4.0) };
        self.last_frame = now;
        let Some(layout) = self.layout.as_mut().filter(|layout| !layout.is_settled()) else {
            self.tick_budget = 0.0;
            return;
        };
        self.idle_frames = 0;
        self.tick_budget += elapsed;
        let steps = if reduced { REDUCED_STEPS } else { ((self.tick_budget + 1.0) / FRAME_MS).floor().min(MAX_STEPS) as u32 };
        self.tick_budget = (self.tick_budget - f64::from(steps) * FRAME_MS).max(0.0);
        let mut ticked = false;
        for _ in 0..steps {
            if !layout.tick() {
                break;
            }
            ticked = true;
        }
        if ticked && !self.adjusted {
            self.fit_now();
        }
    }

    fn glide(&mut self) {
        let shift = self.held(GraphKey::Shift);
        if !matches!(self.press, Some(Press::Pan { .. })) {
            self.pan.x += (1000.0 * self.velocity.x) / 60.0;
            self.pan.y += (1000.0 * self.velocity.y) / 60.0;
            let along = |plus: GraphKey, minus: GraphKey| f64::from(u8::from(self.held(plus))) - f64::from(u8::from(self.held(minus)));
            let dx = along(GraphKey::Left, GraphKey::Right);
            let dy = along(GraphKey::Up, GraphKey::Down);
            if dx != 0.0 || dy != 0.0 {
                self.idle_frames = 0;
                self.adjusted = true;
            }
            let speed = if shift { 3.0 } else { 1.0 };
            self.velocity.x = coast(self.velocity.x, dx, speed);
            self.velocity.y = coast(self.velocity.y, dy, speed);
        }
        let zoom_in = self.held(GraphKey::ZoomIn);
        let zoom_out = self.held(GraphKey::ZoomOut);
        if !zoom_in && !zoom_out {
            return;
        }
        let step = 1.0 + if shift { 0.1 } else { 0.03 };
        if zoom_in {
            self.target_scale *= step;
        }
        if zoom_out {
            self.target_scale /= step;
        }
        self.zoom_center = ORIGIN;
        self.adjusted = true;
        self.idle_frames = 0;
    }

    fn update_zoom(&mut self, reduced: bool) {
        self.target_scale = clamp_scale(self.target_scale);
        let target = self.target_scale;
        let current = self.scale;
        if (if current > target { current / target } else { target / current }) - 1.0 < 0.01 {
            return;
        }
        let center = if self.zoom_center == ORIGIN { Vec2 { x: self.width / 2.0, y: self.height / 2.0 } } else { self.zoom_center };
        let world_x = (center.x - self.pan.x) / current;
        let world_y = (center.y - self.pan.y) / current;
        self.scale = if reduced { target } else { ease(current, target, ZOOM_KEEP) };
        self.pan.x = center.x - world_x * self.scale;
        self.pan.y = center.y - world_y * self.scale;
        self.idle_frames = 0;
    }

    pub fn highlighted(&self) -> Option<usize> {
        match self.press {
            Some(Press::Node { index, .. }) => Some(index),
            _ => self.hover,
        }
    }

    pub fn bounds(&self) -> Bounds {
        let left = -self.pan.x / self.scale;
        let top = -self.pan.y / self.scale;
        Bounds { left, top, right: left + self.width / self.scale, bottom: top + self.height / self.scale }
    }

    pub fn mark_related(&mut self, highlight: Option<usize>) {
        if highlight == self.related_of {
            return;
        }
        self.related_of = highlight;
        self.related.fill(false);
        for other in highlight.and_then(|index| self.neighbors.get(index)).into_iter().flatten() {
            self.related[*other] = true;
        }
    }

    fn reach_of(&self, index: usize) -> f64 {
        (self.nodes[index].size * node_scale_at(self.scale) * self.scale).max(MIN_HIT_RADIUS)
    }

    fn distance_to(&self, layout: &WikiForceLayout, index: usize, point: Vec2) -> f64 {
        let dx = self.pan.x + layout.xs()[index] * self.scale - point.x;
        let dy = self.pan.y + layout.ys()[index] * self.scale - point.y;
        (dx * dx + dy * dy).sqrt()
    }

    pub fn hit_test(&self, point: Vec2) -> Option<usize> {
        let layout = self.layout.as_ref()?;
        let mut best = None;
        let mut best_distance = f64::INFINITY;
        for index in 0..self.nodes.len() {
            let distance = self.distance_to(layout, index, point);
            if distance < best_distance && distance <= self.reach_of(index) {
                best = Some(index);
                best_distance = distance;
            }
        }
        best
    }

    pub fn drop_stale_hover(&mut self) -> bool {
        let (Some(hover), Some(mouse), Some(layout)) = (self.hover, self.mouse, &self.layout) else { return false };
        if self.distance_to(layout, hover, mouse) <= self.reach_of(hover) + 2.0 {
            return false;
        }
        self.hover = None;
        self.idle_frames = 0;
        true
    }

    pub fn is_pressed(&self) -> bool {
        self.press.is_some()
    }

    pub fn cursor(&self) -> &'static str {
        if self.press.is_some() {
            "grabbing"
        } else if self.highlighted().is_some_and(|index| self.nodes[index].page) {
            "pointer"
        } else {
            "grab"
        }
    }

    pub fn release(&mut self) {
        let press = self.press.take();
        if let (Some(Press::Node { index, .. }), Some(layout)) = (press, &mut self.layout) {
            layout.unfix(index);
            layout.set_alpha_target(0.0);
        }
    }

    pub fn pointer_down(&mut self, point: Vec2, now: f64) {
        self.mouse = Some(point);
        if let Some(index) = self.hit_test(point) {
            self.press = Some(Press::Node { index, start: point, click: true });
            self.adjusted = true;
        } else {
            self.press = Some(Press::Pan { base: self.pan, start: point });
            self.last_move = now;
            self.move_interval = 0.0;
            self.velocity = ORIGIN;
        }
    }

    pub fn pointer_move(&mut self, point: Vec2, now: f64) -> bool {
        self.mouse = Some(point);
        match &mut self.press {
            Some(Press::Node { index, start, click }) => {
                let dx = point.x - start.x;
                let dy = point.y - start.y;
                if dx * dx + dy * dy > CLICK_SLOP2 {
                    *click = false;
                }
                let Some(layout) = &mut self.layout else { return false };
                layout.fix(*index, Vec2 { x: (point.x - self.pan.x) / self.scale, y: (point.y - self.pan.y) / self.scale });
                layout.reheat(REHEAT_ALPHA);
                layout.set_alpha_target(REHEAT_ALPHA);
                true
            }
            Some(Press::Pan { base, start }) => {
                let next = Vec2 { x: base.x + point.x - start.x, y: base.y + point.y - start.y };
                self.move_interval = ease(self.move_interval, now - self.last_move, DRAG_KEEP);
                self.last_move = now;
                self.velocity.x = ease(self.velocity.x, next.x - self.pan.x, DRAG_KEEP);
                self.velocity.y = ease(self.velocity.y, next.y - self.pan.y, DRAG_KEEP);
                self.pan = next;
                self.adjusted = true;
                true
            }
            None => {
                let next = self.hit_test(point);
                let changed = next != self.hover;
                self.hover = next;
                changed
            }
        }
    }

    pub fn pointer_up(&mut self, point: Vec2, now: f64, reduced: bool) -> Option<String> {
        let mut opened = None;
        match self.press {
            Some(Press::Node { index, click, .. }) => {
                self.release();
                opened = self.nodes.get(index).filter(|node| click && node.page).map(|node| node.id.clone());
            }
            Some(Press::Pan { .. }) => {
                self.press = None;
                let rest = now - self.last_move;
                self.move_interval = ease(self.move_interval, rest, DRAG_KEEP);
                if rest > REST_MS || self.move_interval <= 0.0 || reduced {
                    self.velocity = ORIGIN;
                } else {
                    self.velocity.x /= self.move_interval;
                    self.velocity.y /= self.move_interval;
                }
            }
            None => {}
        }
        self.hover = self.hit_test(point);
        opened
    }

    pub fn pointer_cancel(&mut self) {
        self.release();
        self.velocity = ORIGIN;
    }

    pub fn pointer_leave(&mut self) -> bool {
        if self.press.is_some() {
            return false;
        }
        self.mouse = None;
        self.hover.take().is_some()
    }

    pub fn wheel(&mut self, point: Vec2, delta_y: f64, delta_mode: u32) {
        self.target_scale = clamp_scale(self.target_scale * wheel_zoom_factor(delta_y, delta_mode));
        self.zoom_center = if self.target_scale < self.scale { ORIGIN } else { point };
        self.adjusted = true;
    }
}

fn known_edges(data: &WikiGraphValue) -> impl Iterator<Item = (usize, usize, bool)> {
    let count = data.nodes.len();
    let known = move |index: i64| usize::try_from(index).ok().filter(|index| *index < count);
    data.edges.iter().filter_map(move |edge| Some((known(edge.source)?, known(edge.target)?, edge.mutual == Some(true))))
}

fn extent(values: &[f64]) -> (f64, f64) {
    values.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), value| (min.min(*value), max.max(*value)))
}

fn coast(velocity: f64, direction: f64, speed: f64) -> f64 {
    let next = ease(velocity, direction * speed, EASE_KEEP);
    if direction == 0.0 && next.abs() < 1e-4 { 0.0 } else { next }
}

pub(crate) fn wrap_label(text: &str, width: f64, mut measure: impl FnMut(&str) -> f64) -> Vec<String> {
    if measure(text) <= width {
        return vec![text.to_owned()];
    }
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(is_space).filter(|word| !word.is_empty()) {
        if line.is_empty() {
            word.clone_into(&mut line);
            continue;
        }
        let kept = line.len();
        line.push(' ');
        line.push_str(word);
        if measure(&line) > width {
            line.truncate(kept);
            lines.push(std::mem::replace(&mut line, word.to_owned()));
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    if lines.is_empty() { vec![text.to_owned()] } else { lines }
}

pub(crate) fn parse_color(value: &str) -> Option<Tint> {
    let rgb = jskit::re!(r"(?i)^rgba?\(\s*([0-9.]+)[\s,]+([0-9.]+)[\s,]+([0-9.]+)(?:\s*[,/]\s*([0-9.]+%?))?\s*\)$");
    let parts = rgb.captures(jskit::text::trim(value)).ok().flatten()?;
    let channel = |index: usize| parts.get(index).map_or(f64::NAN, |part| jskit::num::parse(part.as_str()));
    let alpha = match parts.get(4).map(|part| part.as_str()) {
        None => 1.0,
        Some(part) => {
            let number = jskit::num::parse_float(part).unwrap_or(f64::NAN);
            if part.ends_with('%') { number / 100.0 } else { number }
        }
    };
    Some(Tint { r: channel(1), g: channel(2), b: channel(3), a: alpha.clamp(0.0, 1.0) })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shade {
    r: i32,
    g: i32,
    b: i32,
    thousandths: i32,
}

impl Shade {
    pub fn new(r: f64, g: f64, b: f64, alpha: f64) -> Self {
        Shade { r: r as i32, g: g as i32, b: b as i32, thousandths: (alpha * 1000.0).round() as i32 }
    }

    pub fn of(tint: Tint, alpha: f64) -> Self {
        Shade::new(tint.r, tint.g, tint.b, alpha)
    }

    pub fn write(self, css: &mut String) {
        css.clear();
        let Shade { r, g, b, thousandths } = self;
        let written = write!(css, "rgb({r} {g} {b} / {}.{:03})", thousandths / 1000, thousandths % 1000);
        debug_assert!(written.is_ok());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use shared_content::wiki::MAX_SCALE;

    const TINT: Tint = Tint { r: 10.0, g: 20.0, b: 30.0, a: 0.5 };

    fn palette() -> Palette {
        Palette {
            fill: TINT,
            fill_focused: TINT,
            fill_unresolved: TINT,
            fill_highlight: TINT,
            line: TINT,
            line_highlight: TINT,
            text: TINT,
            arrow: TINT,
            circle: TINT,
        }
    }

    fn data(names: &[&str], edges: &[(i64, i64)]) -> WikiGraphValue {
        let nodes: Vec<_> = names
            .iter()
            .map(|name| json!({ "id": name, "title": format!("{name} 문서"), "kind": if name.starts_with('?') { "unresolved" } else { "page" }, "degree": 0 }))
            .collect();
        let edges: Vec<_> = edges.iter().map(|(source, target)| json!({ "source": source, "target": target })).collect();
        serde_json::from_value(json!({ "nodes": nodes, "edges": edges, "statsLabel": "", "emptyTitle": "", "emptyMessage": "" })).unwrap()
    }

    fn scene(data: &WikiGraphValue) -> GraphScene {
        let mut scene = GraphScene::new(WikiGraphSettings::default());
        scene.resize_to(800.0, 600.0, 2.0);
        scene.set_data(data, &palette());
        scene
    }

    fn settled(data: &WikiGraphValue) -> (GraphScene, f64) {
        let mut scene = scene(data);
        let mut now = 1000.0;
        while !scene.layout.as_ref().unwrap().is_settled() {
            scene.step(now, true);
            now += FRAME_MS;
        }
        (scene, now)
    }

    fn screen(scene: &GraphScene, index: usize) -> Vec2 {
        let layout = scene.layout.as_ref().unwrap();
        Vec2 { x: scene.pan.x + layout.xs()[index] * scene.scale, y: scene.pan.y + layout.ys()[index] * scene.scale }
    }

    fn world(scene: &GraphScene, point: Vec2) -> Vec2 {
        Vec2 { x: (point.x - scene.pan.x) / scene.scale, y: (point.y - scene.pan.y) / scene.scale }
    }

    fn close(left: f64, right: f64) {
        assert!((left - right).abs() < 1e-6, "{left} != {right}");
    }

    const EMPTY_SPOT: Vec2 = Vec2 { x: 2.0, y: 2.0 };

    #[test]
    fn 같은_그래프는_다시_만들지_않고_제목만_바꾼다() {
        let first = data(&["a", "b", "?c"], &[(0, 1), (1, 2)]);
        let mut scene = scene(&first);
        assert!(scene.holds(&first));
        let mut renamed = first.clone();
        renamed.nodes[1].title = "새 제목".to_owned();
        assert!(scene.holds(&renamed));
        scene.retitle(&renamed);
        assert_eq!(scene.nodes[1].title, "새 제목");
        assert!(!scene.holds(&data(&["a", "b"], &[(0, 1)])));
        assert!(!scene.holds(&data(&["a", "b", "?c"], &[(0, 1)])));
        assert!(!scene.holds(&data(&["a", "b", "c"], &[(0, 1), (1, 2)])));
        assert!(!GraphScene::new(WikiGraphSettings::default()).holds(&data(&[], &[])));
    }

    #[test]
    fn 범위를_벗어난_링크는_버린다() {
        let scene = scene(&data(&["a", "b"], &[(0, 1), (0, 5), (-1, 1)]));
        assert_eq!(scene.links.len(), 1);
    }

    #[test]
    fn 새_자료에_남은_노드는_자리와_빛깔을_잇는다() {
        let (mut scene, _) = settled(&data(&["a", "b", "c"], &[(0, 1), (1, 2)]));
        scene.nodes[2].fade = 0.4;
        scene.nodes[2].r = 99.0;
        scene.links[1].alpha = 0.7;
        scene.set_focus(Some("c"));
        let old = (scene.layout.as_ref().unwrap().xs()[2], scene.layout.as_ref().unwrap().ys()[2]);
        scene.set_data(&data(&["c", "b", "d"], &[(1, 0), (1, 2)]), &palette());
        let layout = scene.layout.as_ref().unwrap();
        assert_eq!((layout.xs()[0], layout.ys()[0]), old);
        assert!(layout.alpha() >= REHEAT_ALPHA);
        assert_eq!((scene.nodes[0].fade, scene.nodes[0].r), (0.4, 99.0));
        assert_eq!((scene.nodes[2].fade, scene.nodes[2].r), (0.0, TINT.r));
        assert_eq!(scene.links[0].alpha, 0.7);
        assert_eq!(scene.links[1].alpha, DIMMED_ALPHA * TINT.a);
        assert_eq!(scene.focus_index, Some(0));
    }

    #[test]
    fn 처음에는_모든_노드가_보이게_맞춘다() {
        let (scene, _) = settled(&data(&["a", "b", "c", "d"], &[(0, 1), (1, 2)]));
        assert!(scene.scale <= 1.0);
        for index in 0..4 {
            let point = screen(&scene, index);
            assert!((0.0..=800.0).contains(&point.x) && (0.0..=600.0).contains(&point.y), "{point:?}");
        }
    }

    #[test]
    fn 가장_가까운_노드를_집는다() {
        let (scene, _) = settled(&data(&["a", "b", "c"], &[(0, 1), (1, 2)]));
        for index in 0..3 {
            let point = screen(&scene, index);
            assert_eq!(scene.hit_test(Vec2 { x: point.x + 3.0, y: point.y }), Some(index));
        }
        assert_eq!(scene.hit_test(EMPTY_SPOT), None);
    }

    #[test]
    fn 누른_자리에서_떼면_문서를_연다() {
        let (mut scene, now) = settled(&data(&["a", "?b"], &[(0, 1)]));
        let page = screen(&scene, 0);
        scene.pointer_down(page, now);
        assert_eq!(scene.cursor(), "grabbing");
        assert_eq!(scene.pointer_up(page, now, false).as_deref(), Some("a"));
        let missing = screen(&scene, 1);
        scene.pointer_down(missing, now);
        assert_eq!(scene.pointer_up(missing, now, false), None);
    }

    #[test]
    fn 끌면_문서를_열지_않고_노드를_옮긴다() {
        let (mut scene, now) = settled(&data(&["a", "b"], &[(0, 1)]));
        let from = screen(&scene, 0);
        let to = Vec2 { x: from.x + 30.0, y: from.y + 10.0 };
        scene.pointer_down(from, now);
        scene.pointer_move(Vec2 { x: from.x + 3.0, y: from.y + 4.0 }, now);
        assert!(matches!(scene.press, Some(Press::Node { click: true, .. })));
        scene.pointer_move(to, now);
        assert!(!scene.layout.as_ref().unwrap().is_settled());
        scene.step(now + FRAME_MS, false);
        let held = screen(&scene, 0);
        close(held.x, to.x);
        close(held.y, to.y);
        assert_eq!(scene.pointer_up(to, now, false), None);
        assert!(!scene.is_pressed());
    }

    #[test]
    fn 판을_던지면_미끄러지다_멈춘다() {
        let (mut scene, mut now) = settled(&data(&["a", "b"], &[(0, 1)]));
        scene.pointer_down(EMPTY_SPOT, now);
        let start = scene.pan;
        for step in 1..=4 {
            now += 16.0;
            scene.pointer_move(Vec2 { x: EMPTY_SPOT.x + 10.0 * f64::from(step), y: EMPTY_SPOT.y }, now);
        }
        close(scene.pan.x, start.x + 40.0);
        scene.pointer_up(Vec2 { x: 42.0, y: 2.0 }, now + 8.0, false);
        let released = scene.pan.x;
        let mut last = released;
        let mut moves = 0;
        loop {
            now += FRAME_MS;
            scene.step(now, false);
            if scene.pan.x == last {
                break;
            }
            assert!(scene.pan.x > last);
            last = scene.pan.x;
            moves += 1;
        }
        assert!(moves > 5 && moves < 200, "{moves}");
        close(scene.pan.y, start.y);
    }

    #[test]
    fn 멈췄다_떼거나_움직임을_줄이면_미끄러지지_않는다() {
        for (rest, reduced) in [(150.0, false), (8.0, true)] {
            let (mut scene, now) = settled(&data(&["a", "b"], &[(0, 1)]));
            scene.pointer_down(EMPTY_SPOT, now);
            scene.pointer_move(Vec2 { x: 40.0, y: 2.0 }, now + 16.0);
            scene.pointer_up(Vec2 { x: 40.0, y: 2.0 }, now + 16.0 + rest, reduced);
            let pan = scene.pan;
            scene.step(now + 200.0, reduced);
            assert_eq!(scene.pan, pan);
        }
    }

    #[test]
    fn 휠은_가리킨_자리를_붙들고_키운다() {
        let (mut scene, mut now) = settled(&data(&["a", "b", "c"], &[(0, 1)]));
        let point = Vec2 { x: 200.0, y: 150.0 };
        let before = world(&scene, point);
        let scale = scene.scale;
        scene.wheel(point, -100.0, 0);
        for _ in 0..60 {
            now += FRAME_MS;
            scene.step(now, false);
        }
        assert!(scene.scale > scale);
        let after = world(&scene, point);
        close(before.x, after.x);
        close(before.y, after.y);
    }

    #[test]
    fn 휠로_줄이면_가운데를_붙들고_배율은_끝에서_멈춘다() {
        let (mut scene, mut now) = settled(&data(&["a", "b", "c"], &[(0, 1)]));
        let middle = Vec2 { x: 400.0, y: 300.0 };
        let before = world(&scene, middle);
        scene.wheel(EMPTY_SPOT, 200.0, 0);
        now += FRAME_MS;
        scene.step(now, true);
        let after = world(&scene, middle);
        close(before.x, after.x);
        close(before.y, after.y);
        for _ in 0..200 {
            scene.wheel(EMPTY_SPOT, -500.0, 0);
        }
        scene.step(now, true);
        close(scene.scale, MAX_SCALE);
    }

    #[test]
    fn 화살표_키는_누르는_동안만_옮긴다() {
        let (mut scene, mut now) = settled(&data(&["a", "b"], &[(0, 1)]));
        let start = scene.pan;
        assert!(scene.set_key(GraphKey::Right, true));
        assert!(!scene.set_key(GraphKey::Right, true));
        for _ in 0..10 {
            now += FRAME_MS;
            scene.step(now, false);
        }
        assert!(scene.pan.x < start.x);
        assert_eq!(scene.pan.y, start.y);
        assert!(scene.set_key(GraphKey::Right, false));
        for _ in 0..200 {
            now += FRAME_MS;
            scene.step(now, false);
        }
        let rest = scene.pan;
        scene.step(now + FRAME_MS, false);
        assert_eq!(scene.pan, rest);
    }

    #[test]
    fn 할_일이_없으면_예순_장_뒤에_쉰다() {
        let (mut scene, mut now) = settled(&data(&["a", "b"], &[(0, 1)]));
        scene.wake();
        let mut frames = 0;
        while !scene.is_idle() {
            now += FRAME_MS;
            scene.step(now, false);
            scene.count_frame();
            frames += 1;
        }
        assert_eq!(frames, IDLE_FRAMES + 1);
        scene.wake();
        assert!(!scene.is_idle());
    }

    #[test]
    fn 손대기_전에는_크기가_바뀌면_다시_맞추고_뒤에는_가운데만_옮긴다() {
        let (mut scene, now) = settled(&data(&["a", "b", "c", "d", "e"], &[(0, 1)]));
        assert!(!scene.resize_to(800.0, 600.0, 2.0));
        assert!(scene.resize_to(80.0, 60.0, 2.0));
        let small = scene.scale;
        assert!(small < 1.0);
        scene.pointer_down(EMPTY_SPOT, now);
        scene.pointer_move(EMPTY_SPOT, now + 16.0);
        scene.pointer_up(EMPTY_SPOT, now + 200.0, false);
        let pan = scene.pan;
        scene.resize_to(180.0, 100.0, 2.0);
        assert_eq!(scene.scale, small);
        assert_eq!(scene.pan, Vec2 { x: pan.x + 50.0, y: pan.y + 20.0 });
        scene.fit();
        assert!(scene.scale > small);
    }

    #[test]
    fn 가리킨_노드의_이웃만_짚는다() {
        let (mut scene, now) = settled(&data(&["a", "b", "?c", "d"], &[(0, 1), (2, 0)]));
        assert!(scene.pointer_move(screen(&scene, 0), now));
        assert!(!scene.pointer_move(screen(&scene, 0), now));
        assert_eq!(scene.cursor(), "pointer");
        scene.mark_related(scene.highlighted());
        assert_eq!(scene.related, [false, true, true, false]);
        assert!(scene.pointer_leave());
        assert!(!scene.pointer_leave());
        assert_eq!(scene.cursor(), "grab");
        scene.mark_related(scene.highlighted());
        assert_eq!(scene.related, [false; 4]);
        scene.pointer_move(screen(&scene, 2), now);
        assert_eq!(scene.cursor(), "grab");
    }

    #[test]
    fn 노드가_손끝에서_멀어지면_짚음을_푼다() {
        let (mut scene, now) = settled(&data(&["a", "b"], &[(0, 1)]));
        scene.pointer_move(screen(&scene, 0), now);
        assert!(!scene.drop_stale_hover());
        scene.pan.x += 100.0;
        assert!(scene.drop_stale_hover());
        assert_eq!(scene.highlighted(), None);
    }

    #[test]
    fn 힘이_바뀔_때만_다시_움직인다() {
        let (mut scene, _) = settled(&data(&["a", "b"], &[(0, 1)]));
        let size = scene.nodes[0].size;
        let mut settings = scene.settings.clone();
        settings.node_size_multiplier = (settings.node_size_multiplier.0 * 2.0).into();
        scene.set_settings(settings.clone());
        assert!(scene.nodes[0].size > size);
        assert!(scene.layout.as_ref().unwrap().is_settled());
        settings.link_distance = (settings.link_distance.0 + 50.0).into();
        scene.set_settings(settings);
        assert!(!scene.layout.as_ref().unwrap().is_settled());
    }

    #[test]
    fn 화면_밖은_그리지_않는다() {
        let bounds = Bounds { left: 0.0, top: 0.0, right: 100.0, bottom: 100.0 };
        let at = |x: f64, y: f64| Vec2 { x, y };
        assert!(bounds.misses_segment(at(-50.0, 10.0), at(-5.0, 90.0), 4.0));
        assert!(!bounds.misses_segment(at(-50.0, 10.0), at(-5.0, 90.0), 5.0));
        assert!(!bounds.misses_segment(at(-50.0, 50.0), at(150.0, 50.0), 0.0));
        assert!(bounds.misses_circle(110.0, 50.0, 8.0));
        assert!(!bounds.misses_circle(110.0, 50.0, 9.0));
        assert!(!bounds.misses_label(-300.0, -200.0));
        assert!(bounds.misses_label(50.0, 101.0));
    }

    fn wrap(text: &str) -> Vec<String> {
        wrap_label(text, 6.0, |line| line.chars().count() as f64)
    }

    #[test]
    fn 이름표는_낱말에서_줄을_바꾼다() {
        assert_eq!(wrap("짧다"), ["짧다"]);
        assert_eq!(wrap("가나 다라 마바"), ["가나 다라", "마바"]);
        assert_eq!(wrap("아주아주아주긴말 뒤"), ["아주아주아주긴말", "뒤"]);
        assert_eq!(wrap("  가나다   라마바  "), ["가나다", "라마바"]);
        assert_eq!(wrap("         "), ["         "]);
        assert_eq!(wrap(""), [""]);
    }

    #[test]
    fn 계산된_빛깔을_읽는다() {
        let tint = |r, g, b, a| Some(Tint { r, g, b, a });
        assert_eq!(parse_color("rgb(1, 2, 3)"), tint(1.0, 2.0, 3.0, 1.0));
        assert_eq!(parse_color(" rgba(1, 2, 3, 0.25) "), tint(1.0, 2.0, 3.0, 0.25));
        assert_eq!(parse_color("rgb(1.5 2 3 / 40%)"), tint(1.5, 2.0, 3.0, 0.4));
        assert_eq!(parse_color("rgba(1, 2, 3, 7)"), tint(1.0, 2.0, 3.0, 1.0));
        assert_eq!(parse_color("oklch(0.5 0.1 20)"), None);
        assert_eq!(parse_color(""), None);
    }

    #[test]
    fn 칠은_정해진_꼴로_적는다() {
        let mut css = "낡은 글".to_owned();
        Shade::of(Tint { r: 12.9, g: 0.0, b: 255.0, a: 1.0 }, 0.05).write(&mut css);
        assert_eq!(css, "rgb(12 0 255 / 0.050)");
        Shade::new(1.0, 2.0, 3.0, 1.0).write(&mut css);
        assert_eq!(css, "rgb(1 2 3 / 1.000)");
        assert_eq!(Shade::new(1.0, 2.0, 3.0, 0.5), Shade::new(1.4, 2.0, 3.0, 0.5004));
    }

    fn golden() -> Value {
        serde_json::from_str(include_str!("../tests/golden/graph-scene.json")).unwrap()
    }

    fn number(value: &Value) -> f64 {
        value.as_f64().unwrap_or(f64::NAN)
    }

    fn near(actual: &[f64], expected: &Value, at: &str) {
        let expected: Vec<f64> = expected.as_array().unwrap().iter().map(number).collect();
        assert_eq!(actual.len(), expected.len(), "{at}");
        for (index, (left, right)) in actual.iter().zip(&expected).enumerate() {
            let same = (left.is_nan() && right.is_nan()) || (left - right).abs() <= 1e-9 * right.abs().max(1.0);
            assert!(same, "{at} [{index}]: {left} != {right}");
        }
    }

    struct Player {
        scene: GraphScene,
        reduced: bool,
        shown: bool,
        queued: bool,
        cursor: Option<&'static str>,
        opened: Vec<String>,
    }

    impl Player {
        fn changed(&mut self) {
            self.scene.wake();
            self.queued |= self.shown;
        }

        fn pointed(&mut self) {
            self.cursor = Some(self.scene.cursor());
            self.changed();
        }

        fn frame(&mut self, now: f64) {
            self.queued = false;
            if !self.shown || self.scene.is_idle() {
                return;
            }
            self.scene.step(now, self.reduced);
            if self.scene.drop_stale_hover() {
                self.cursor = Some(self.scene.cursor());
            }
            self.scene.count_frame();
            self.queued = true;
        }

        fn play(&mut self, op: &[Value], at: &str) {
            let point = || Vec2 { x: number(&op[1]), y: number(&op[2]) };
            match op[0].as_str().unwrap() {
                "resize" => {
                    if self.scene.resize_to(number(&op[1]), number(&op[2]), number(&op[3])) {
                        self.changed();
                    }
                }
                "shown" => {
                    self.shown = op[1] == true;
                    if self.shown {
                        self.changed();
                    } else {
                        self.queued = false;
                        self.scene.rest();
                    }
                }
                "data" => {
                    let ids = op[1].as_array().unwrap().iter().map(|id| id.as_str().unwrap()).collect::<Vec<_>>();
                    let edges = op[2].as_array().unwrap().iter().map(|edge| (edge[0].as_i64().unwrap(), edge[1].as_i64().unwrap())).collect::<Vec<_>>();
                    let mut graph = data(&ids, &edges);
                    for (edge, given) in graph.edges.iter_mut().zip(op[2].as_array().unwrap()) {
                        edge.mutual = (given[2] == true).then_some(true);
                    }
                    self.scene.set_data(&graph, &palette());
                    self.changed();
                }
                "frame" => {
                    assert_eq!(self.queued, op[2] == true, "{at} 다음 장");
                    if self.queued {
                        self.frame(number(&op[1]));
                    }
                }
                "down" => {
                    self.scene.pointer_down(point(), number(&op[3]));
                    self.pointed();
                }
                "move" => {
                    let pressed = self.scene.is_pressed();
                    if self.scene.pointer_move(point(), number(&op[3])) {
                        if !pressed {
                            self.cursor = Some(self.scene.cursor());
                        }
                        self.changed();
                    }
                }
                "up" => {
                    self.opened.extend(self.scene.pointer_up(point(), number(&op[3]), self.reduced));
                    self.pointed();
                }
                "cancel" => {
                    self.scene.pointer_cancel();
                    self.pointed();
                }
                "leave" => {
                    if self.scene.pointer_leave() {
                        self.pointed();
                    }
                }
                "wheel" => {
                    self.scene.wheel(point(), number(&op[3]), op[4].as_u64().unwrap() as u32);
                    self.changed();
                }
                "key" => {
                    let key = match op[1].as_str().unwrap() {
                        "up" => GraphKey::Up,
                        "down" => GraphKey::Down,
                        "left" => GraphKey::Left,
                        "right" => GraphKey::Right,
                        "zoomin" => GraphKey::ZoomIn,
                        "zoomout" => GraphKey::ZoomOut,
                        _ => GraphKey::Shift,
                    };
                    if self.scene.set_key(key, op[2] == true) {
                        self.changed();
                    }
                }
                "fit" => {
                    self.scene.fit();
                    self.changed();
                }
                "settings" => {
                    let mut settings = self.scene.settings.clone();
                    settings.center_strength = number(&op[1]).into();
                    settings.repel_strength = number(&op[2]).into();
                    settings.link_strength = number(&op[3]).into();
                    settings.link_distance = number(&op[4]).into();
                    settings.node_size_multiplier = number(&op[5]).into();
                    self.scene.set_settings(settings);
                    self.changed();
                }
                "focus" => {
                    self.scene.set_focus(op[1].as_str());
                    self.changed();
                }
                other => panic!("{other}"),
            }
        }

        fn check(&self, state: &[Value], at: &str) {
            let scene = &self.scene;
            let (xs, ys, alpha) = scene.layout.as_ref().map_or((&[][..], &[][..], 0.0), |layout| (layout.xs(), layout.ys(), layout.alpha()));
            let total = |values: &[f64]| values.iter().enumerate().map(|(index, value)| value * (index as f64 + 1.0)).sum::<f64>();
            let numbers = [scene.scale, scene.target_scale, scene.pan.x, scene.pan.y, scene.velocity.x, scene.velocity.y, alpha, total(xs), total(ys)];
            near(&numbers, &state[0], at);
            let press = scene.press.map(|press| match press {
                Press::Node { index, .. } => index as i64,
                Press::Pan { .. } => -1,
            });
            assert_eq!(json!([scene.idle_frames, scene.hover, press, scene.focus_index, scene.adjusted]), state[1], "{at}");
            assert_eq!(json!(self.cursor), state[2], "{at}");
            assert_eq!(json!(self.opened.len()), state[3], "{at}");
            if let Some(full) = state.get(4) {
                near(xs, &full[0], at);
                near(ys, &full[1], at);
                near(&scene.nodes.iter().map(|node| node.size).collect::<Vec<_>>(), &full[2], at);
            }
        }
    }

    #[test]
    fn 원본과_한_장씩_같은_수로_움직인다() {
        for (round, play) in golden()["plays"].as_array().unwrap().iter().enumerate() {
            let scene = GraphScene::new(WikiGraphSettings::default());
            let mut player = Player { scene, reduced: play["reduced"] == true, shown: false, queued: false, cursor: None, opened: Vec::new() };
            let steps = play["ops"].as_array().unwrap().iter().zip(play["states"].as_array().unwrap());
            for (index, (op, state)) in steps.enumerate() {
                let op = op.as_array().unwrap();
                let at = format!("{round}번 놀이 {index}번째 {}", op[0]);
                player.play(op, &at);
                player.check(state.as_array().unwrap(), &at);
            }
            assert_eq!(json!(player.opened), play["opened"], "{round}번 놀이");
        }
    }

    #[test]
    fn 이름표를_원본처럼_나눈다() {
        let golden = golden();
        let char_width = number(&golden["char"]);
        for case in golden["labels"].as_array().unwrap() {
            let width = (shared_content::wiki::LABEL_WRAP_WIDTH * 16.0) / number(&case["font"]);
            let lines = wrap_label(case["title"].as_str().unwrap(), width, |text| text.encode_utf16().count() as f64 * char_width);
            assert_eq!(json!(lines), case["lines"], "{case}");
        }
    }

    #[test]
    fn 빛깔을_원본처럼_읽는다() {
        for case in golden()["colors"].as_array().unwrap() {
            let Tint { r, g, b, a } = parse_color(case["color"].as_str().unwrap()).unwrap_or(FALLBACK_TINT);
            near(&[r, g, b, a], &case["fill"], &case.to_string());
        }
    }
}
