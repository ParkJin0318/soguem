use serde_json::json;
use ui_base::{SectionID, read_stored, write_stored};

#[derive(Clone, Debug, PartialEq)]
pub struct PaneLayout {
    pub sections: Vec<SectionID>,
    pub focus: usize,
    pub ratio: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SavedPanes {
    pub sections: Vec<SectionID>,
    pub ratio: f64,
}

pub struct PaneRatio {
    pub min: f64,
    pub max: f64,
    pub initial: f64,
}

pub struct PaneKeyStep {
    pub small: f64,
    pub large: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RatioBounds {
    pub min: f64,
    pub max: f64,
}

pub const PANE_MIN_PX: f64 = 320.0;
pub const PANE_RATIO: PaneRatio = PaneRatio { min: 0.15, max: 0.85, initial: 0.5 };
pub const PANE_KEY_STEP_PX: PaneKeyStep = PaneKeyStep { small: 8.0, large: 32.0 };

const MAX_PANES: usize = 2;
const STORAGE_KEY: &str = "soguem.panes";

pub fn single_pane(section: &str) -> PaneLayout {
    PaneLayout { sections: vec![section.to_owned()], focus: 0, ratio: PANE_RATIO.initial }
}

pub fn is_split(layout: &PaneLayout) -> bool {
    layout.sections.len() > 1
}

pub fn focused_section(layout: &PaneLayout) -> &str {
    layout.sections.get(layout.focus).unwrap_or(&layout.sections[0])
}

pub fn open_section(layout: &PaneLayout, section: &str, beside: bool) -> PaneLayout {
    let mut next = layout.clone();
    if let Some(at) = layout.sections.iter().position(|open| open == section) {
        next.focus = at;
    } else if !beside {
        next.sections[layout.focus] = section.to_owned();
    } else if !is_split(layout) {
        next.sections.push(section.to_owned());
        next.focus = 1;
    } else {
        next.focus = if layout.focus == 0 { 1 } else { 0 };
        next.sections[next.focus] = section.to_owned();
    }
    next
}

pub fn close_pane(layout: &PaneLayout, index: usize) -> PaneLayout {
    let mut next = layout.clone();
    if is_split(layout) && index < layout.sections.len() {
        next.sections.remove(index);
        next.focus = 0;
    }
    next
}

pub fn focus_pane(layout: &PaneLayout, index: usize) -> PaneLayout {
    let focus = if index < layout.sections.len() { index } else { layout.focus };
    PaneLayout { focus, ..layout.clone() }
}

pub fn swap_panes(layout: &PaneLayout) -> PaneLayout {
    if !is_split(layout) {
        return layout.clone();
    }
    let sections: Vec<SectionID> = layout.sections.iter().rev().cloned().collect();
    PaneLayout { focus: sections.len() - 1 - layout.focus, sections, ratio: 1.0 - layout.ratio }
}

pub fn cycle_focus(layout: &PaneLayout, step: i64) -> PaneLayout {
    let count = layout.sections.len() as i64;
    let focus = if count < 2 { layout.focus } else { (layout.focus as i64 + step).rem_euclid(count) as usize };
    PaneLayout { focus, ..layout.clone() }
}

pub fn normalize_panes(layout: &PaneLayout, shows: impl Fn(&str) -> bool, home: &str) -> PaneLayout {
    let first = |index: usize, section: &SectionID| layout.sections.iter().position(|open| open == section) == Some(index);
    let sections: Vec<SectionID> =
        layout.sections.iter().enumerate().filter(|(index, section)| shows(section) && first(*index, section)).map(|(_, section)| section.clone()).collect();
    if sections.len() == layout.sections.len() {
        return layout.clone();
    }
    if sections.is_empty() {
        return PaneLayout { ratio: layout.ratio, ..single_pane(home) };
    }
    let focused = layout.sections.get(layout.focus);
    let focus = focused.and_then(|focused| sections.iter().position(|section| section == focused)).unwrap_or(0);
    PaneLayout { sections, focus, ratio: layout.ratio }
}

pub fn ratio_bounds(width: f64) -> Option<RatioBounds> {
    if width < PANE_MIN_PX * 2.0 {
        return None;
    }
    Some(RatioBounds { min: PANE_RATIO.min.max(PANE_MIN_PX / width), max: PANE_RATIO.max.min(1.0 - PANE_MIN_PX / width) })
}

pub fn clamp_ratio(ratio: f64, width: f64) -> f64 {
    match ratio_bounds(width) {
        None => PANE_RATIO.initial,
        Some(bounds) => bounds.max.min(bounds.min.max(if ratio.is_finite() { ratio } else { PANE_RATIO.initial })),
    }
}

pub fn start_panes(saved: Option<&SavedPanes>, hashed: Option<&str>, first: &str) -> PaneLayout {
    let start = hashed.unwrap_or(first);
    let Some(saved) = saved else { return single_pane(start) };
    if !saved.sections.iter().any(|section| section == start) {
        return PaneLayout { ratio: saved.ratio, ..single_pane(start) };
    }
    open_section(&PaneLayout { sections: saved.sections.clone(), focus: 0, ratio: saved.ratio }, start, false)
}

pub fn load_panes(is_section: impl Fn(&str) -> bool) -> Option<SavedPanes> {
    let value = read_stored(STORAGE_KEY)?;
    let entries = value.get("sections")?.as_array()?;
    let sections: Vec<SectionID> = entries.iter().filter_map(|id| id.as_str()).filter(|id| is_section(id)).take(MAX_PANES).map(str::to_owned).collect();
    if sections.is_empty() {
        return None;
    }
    let ratio = value.get("ratio").and_then(|ratio| ratio.as_f64()).unwrap_or(PANE_RATIO.initial);
    Some(SavedPanes { sections, ratio })
}

pub fn save_panes(layout: &PaneLayout) {
    write_stored(STORAGE_KEY, &json!({ "sections": layout.sections, "ratio": layout.ratio }));
}
