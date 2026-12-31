use std::sync::LazyLock;

use jskit::Num;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::force_layout::WikiForces;
use super::graph::WikiGraphEdge;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WikiGraphLimit {
    pub min: f64,
    pub max: f64,
    pub step: Option<f64>,
}

impl WikiGraphLimit {
    const fn new(min: f64, max: f64) -> Self {
        WikiGraphLimit { min, max, step: None }
    }

    const fn stepped(min: f64, max: f64, step: f64) -> Self {
        WikiGraphLimit { min, max, step: Some(step) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WikiGraphLimits {
    pub text_fade_multiplier: WikiGraphLimit,
    pub node_size_multiplier: WikiGraphLimit,
    pub line_size_multiplier: WikiGraphLimit,
    pub center_strength: WikiGraphLimit,
    pub repel_strength: WikiGraphLimit,
    pub link_strength: WikiGraphLimit,
    pub link_distance: WikiGraphLimit,
}

pub const WIKI_GRAPH_LIMITS: WikiGraphLimits = WikiGraphLimits {
    text_fade_multiplier: WikiGraphLimit::stepped(-3.0, 3.0, 0.1),
    node_size_multiplier: WikiGraphLimit::new(0.1, 5.0),
    line_size_multiplier: WikiGraphLimit::new(0.1, 5.0),
    center_strength: WikiGraphLimit::new(0.0, 1.0),
    repel_strength: WikiGraphLimit::new(0.0, 20.0),
    link_strength: WikiGraphLimit::new(0.0, 1.0),
    link_distance: WikiGraphLimit::stepped(30.0, 500.0, 1.0),
};

const CURVE_BASE: f64 = 0.01;

fn curve(value: f64) -> f64 {
    (CURVE_BASE.powf(1.0 - value) - CURVE_BASE) / (1.0 - CURVE_BASE)
}

fn inverse_curve(value: f64) -> f64 {
    1.0 - (value * (1.0 - CURVE_BASE) + CURVE_BASE).ln() / CURVE_BASE.ln()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiGraphSettings {
    pub search: String,
    pub hide_unresolved: bool,
    pub show_orphans: bool,
    pub show_arrow: bool,
    pub text_fade_multiplier: Num,
    pub node_size_multiplier: Num,
    pub line_size_multiplier: Num,
    pub center_strength: Num,
    pub repel_strength: Num,
    pub link_strength: Num,
    pub link_distance: Num,
}

impl Default for WikiGraphSettings {
    fn default() -> Self {
        WikiGraphSettings {
            search: String::new(),
            hide_unresolved: false,
            show_orphans: true,
            show_arrow: false,
            text_fade_multiplier: Num(0.0),
            node_size_multiplier: Num(1.0),
            line_size_multiplier: Num(1.0),
            center_strength: Num(inverse_curve(0.1)),
            repel_strength: Num(10.0),
            link_strength: Num(inverse_curve(1.0)),
            link_distance: Num(250.0),
        }
    }
}

pub static DEFAULT_WIKI_GRAPH_SETTINGS: LazyLock<WikiGraphSettings> = LazyLock::new(WikiGraphSettings::default);

pub fn parse_wiki_graph_settings(raw: &Value) -> WikiGraphSettings {
    let fallback = WikiGraphSettings::default();
    let Some(raw) = raw.as_object() else { return fallback };
    let limits = WIKI_GRAPH_LIMITS;
    WikiGraphSettings {
        search: raw.get("search").and_then(Value::as_str).map_or(fallback.search, str::to_owned),
        hide_unresolved: flag(raw, "hideUnresolved", fallback.hide_unresolved),
        show_orphans: flag(raw, "showOrphans", fallback.show_orphans),
        show_arrow: flag(raw, "showArrow", fallback.show_arrow),
        text_fade_multiplier: ranged(raw, "textFadeMultiplier", limits.text_fade_multiplier, fallback.text_fade_multiplier),
        node_size_multiplier: ranged(raw, "nodeSizeMultiplier", limits.node_size_multiplier, fallback.node_size_multiplier),
        line_size_multiplier: ranged(raw, "lineSizeMultiplier", limits.line_size_multiplier, fallback.line_size_multiplier),
        center_strength: ranged(raw, "centerStrength", limits.center_strength, fallback.center_strength),
        repel_strength: ranged(raw, "repelStrength", limits.repel_strength, fallback.repel_strength),
        link_strength: ranged(raw, "linkStrength", limits.link_strength, fallback.link_strength),
        link_distance: ranged(raw, "linkDistance", limits.link_distance, fallback.link_distance),
    }
}

fn flag(raw: &Map<String, Value>, key: &str, fallback: bool) -> bool {
    raw.get(key).and_then(Value::as_bool).unwrap_or(fallback)
}

fn ranged(raw: &Map<String, Value>, key: &str, limit: WikiGraphLimit, fallback: Num) -> Num {
    raw.get(key).and_then(Value::as_f64).map_or(fallback, |value| Num(clamp(value, limit.min, limit.max)))
}

pub fn forces_of(settings: &WikiGraphSettings) -> WikiForces {
    let repel = settings.repel_strength.0;
    WikiForces {
        center_strength: curve(settings.center_strength.0),
        repel_strength: repel * (repel * repel),
        link_strength: curve(settings.link_strength.0),
        link_distance: settings.link_distance.0,
    }
}

pub fn node_weights(node_count: usize, edges: &[WikiGraphEdge]) -> Vec<f64> {
    let mut weights = vec![0.0; node_count];
    let known = |index: i64| usize::try_from(index).ok().filter(|index| *index < node_count);
    for edge in edges {
        let (Some(source), Some(target)) = (known(edge.source), known(edge.target)) else { continue };
        let count = if edge.mutual == Some(true) { 2.0 } else { 1.0 };
        weights[source] += count;
        weights[target] += count;
    }
    weights
}

pub fn node_size(weight: f64, multiplier: f64) -> f64 {
    multiplier * (3.0 * (weight + 1.0).sqrt()).clamp(8.0, 30.0)
}

pub fn node_scale_at(scale: f64) -> f64 {
    (1.0 / scale).sqrt()
}

pub fn text_alpha_at(scale: f64, fade_multiplier: f64) -> f64 {
    clamp(scale.log2() + 1.0 - fade_multiplier, 0.0, 1.0)
}

pub fn arrow_alpha_at(scale: f64) -> f64 {
    clamp(2.0 * (scale - 0.3), 0.0, 1.0)
}

pub fn label_font_size(size: f64) -> f64 {
    14.0 + size / 4.0
}

pub const LABEL_WRAP_WIDTH: f64 = 300.0;
pub const LABEL_GAP: f64 = 5.0;
pub const LABEL_HOVER_SHIFT: f64 = 15.0;
pub const DIMMED_ALPHA: f64 = 0.2;
pub const EASE_KEEP: f64 = 0.9;

pub fn ease(current: f64, target: f64, keep: f64) -> f64 {
    current * keep + target * (1.0 - keep)
}

pub const MIN_SCALE: f64 = 1.0 / 128.0;
pub const MAX_SCALE: f64 = 8.0;
pub const ZOOM_KEEP: f64 = 0.85;

pub fn clamp_scale(scale: f64) -> f64 {
    clamp(scale, MIN_SCALE, MAX_SCALE)
}

pub fn wheel_zoom_factor(delta_y: f64, delta_mode: u32) -> f64 {
    let pixels = match delta_mode {
        1 => delta_y * 40.0,
        2 => delta_y * 800.0,
        _ => delta_y,
    };
    1.5_f64.powf(-pixels / 120.0)
}

fn clamp(value: f64, min: f64, max: f64) -> f64 {
    value.max(min).min(max)
}
