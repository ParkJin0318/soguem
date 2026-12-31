use std::cell::RefCell;
use std::rc::Rc;

use jskit::{num, time};
use shared_protocol::protocol::{MeetingLevelEvent, RecordingClock};
use ui_base::prelude::*;
use ui_base::{ElementRef, Frame, frame, use_core_event, use_element, use_layout};
use ui_kit::chart::use_width;
use ui_kit::ui::{InkColor, Text, TextColor, TextLook, TextType, TextWeight, Timer, TimerFormat, use_media_query};
use ui_kit::{Role, StatusDot};
use wasm_bindgen::JsCast;

use crate::helpers::elapsed_seconds;

const GAP: f64 = 2.0;

#[derive(Clone, Copy, PartialEq)]
struct Look {
    bars: usize,
    height: f64,
    bar_width: f64,
    active: bool,
    reduced: bool,
}

impl Look {
    fn width(&self) -> f64 {
        self.bars as f64 * self.bar_width + (self.bars as f64 - 1.0) * GAP
    }
}

struct Levels {
    look: Look,
    targets: Vec<f64>,
    shown: Vec<f64>,
    frame: Option<Frame>,
}

fn fit(values: &mut Vec<f64>, bars: usize) {
    if values.len() > bars {
        values.drain(..values.len() - bars);
    } else {
        values.splice(0..0, std::iter::repeat_n(0.0, bars - values.len()));
    }
}

fn push(values: &mut Vec<f64>, value: f64, bars: usize) {
    values.push(value);
    if values.len() > bars {
        values.remove(0);
    }
}

impl Levels {
    fn new(look: Look) -> Self {
        Levels { look, targets: vec![0.0; look.bars], shown: vec![0.0; look.bars], frame: None }
    }

    fn set_look(&mut self, look: Look) {
        self.look = look;
        fit(&mut self.targets, look.bars);
        fit(&mut self.shown, look.bars);
    }

    fn heard(&mut self, level: f64) {
        push(&mut self.targets, level.clamp(0.0, 1.0), self.look.bars);
        push(&mut self.shown, 0.0, self.look.bars);
    }

    fn step(&mut self) -> bool {
        let mut moving = false;
        for (shown, target) in self.shown.iter_mut().zip(&self.targets) {
            let next = if self.look.reduced { *target } else { *shown + (target - *shown) * 0.35 };
            *shown = if (target - next).abs() < 0.004 { *target } else { next };
            moving |= shown != target;
        }
        moving
    }
}

#[derive(Clone)]
struct Meter {
    canvas: ElementRef,
    levels: Rc<RefCell<Levels>>,
}

impl Meter {
    fn draw(&self) {
        self.levels.borrow_mut().frame = None;
        let Some(canvas) = self.canvas.get().and_then(|element| element.dyn_into::<web_sys::HtmlCanvasElement>().ok()) else { return };
        let Some(context) = canvas.get_context("2d").ok().flatten().and_then(|context| context.dyn_into::<web_sys::CanvasRenderingContext2d>().ok()) else {
            return;
        };
        let look = self.levels.borrow().look;
        let (width, height) = (look.width(), look.height);
        let scale = match ui_base::window().device_pixel_ratio() {
            ratio if ratio > 0.0 => ratio,
            _ => 1.0,
        };
        let pixels = num::round(width * scale) as u32;
        if canvas.width() != pixels {
            canvas.set_width(pixels);
            canvas.set_height(num::round(height * scale) as u32);
        }
        let _ = context.set_transform(scale, 0.0, 0.0, scale, 0.0, 0.0);
        context.clear_rect(0.0, 0.0, width, height);
        if let Ok(Some(style)) = ui_base::window().get_computed_style(&canvas) {
            context.set_fill_style_str(&style.get_property_value("color").unwrap_or_default());
        }
        let moving = self.levels.borrow_mut().step();
        for (index, shown) in self.levels.borrow().shown.iter().enumerate() {
            let bar_height = (shown * height).max(2.0);
            context.begin_path();
            let _ = context.round_rect_with_f64(
                index as f64 * (look.bar_width + GAP),
                (height - bar_height) / 2.0,
                look.bar_width,
                bar_height,
                look.bar_width / 2.0,
            );
            context.fill();
        }
        if moving && look.active {
            self.schedule();
        }
    }

    fn schedule(&self) {
        let meter = self.clone();
        let next = frame(move || meter.draw());
        self.levels.borrow_mut().frame = Some(next);
    }

    fn heard(&self, level: f64) {
        let idle = {
            let mut levels = self.levels.borrow_mut();
            levels.heard(level);
            levels.look.active && levels.frame.is_none()
        };
        if idle {
            self.schedule();
        }
    }

    fn cancel(&self) {
        let waiting = self.levels.borrow_mut().frame.take();
        if let Some(waiting) = waiting {
            waiting.cancel();
        }
    }
}

#[component]
pub fn LevelMeter(bars: usize, height: f64, #[props(default = 2.0)] bar_width: f64, active: bool, #[props(default)] paused: bool) -> Element {
    let canvas = use_element();
    let reduced = use_media_query("(prefers-reduced-motion: reduce)");
    let look = Look { bars, height, bar_width, active, reduced };
    let meter = use_hook(|| Meter { canvas, levels: Rc::new(RefCell::new(Levels::new(look))) });
    meter.levels.borrow_mut().set_look(look);

    use_core_event("meetings.level", {
        let meter = meter.clone();
        move |event: MeetingLevelEvent| meter.heard(event.level.0)
    });
    use_layout((active, paused, bars, num::to_string(height)), {
        let meter = meter.clone();
        move || {
            if active {
                meter.draw();
            }
            move || meter.cancel()
        }
    });

    let style = format!("width:{}px;height:{}px", look.width(), height);
    rsx! {
        canvas { class: "mt-meter", "data-muted": "{paused}", style, "aria-hidden": "true", onmounted: canvas.mount() }
    }
}

#[component]
pub fn FillMeter(height: f64, bar_width: f64, active: bool, #[props(default)] paused: bool, class: Option<String>) -> Element {
    let (element, width) = use_width();
    let bars = ((width + GAP) / (bar_width + GAP)).floor().max(8.0) as usize;
    rsx! {
        div { class: classes!("mt-fill-meter", class), style: "height:{height}px", onmounted: element.mount(),
            if width > 0.0 {
                LevelMeter { bars, height, bar_width, active, paused }
            }
        }
    }
}

#[component]
pub fn RecordingPulse(active: bool, label: Option<String>) -> Element {
    rsx! { StatusDot { role: active.then_some(Role::Red), pulse: active, label } }
}

#[component]
pub fn Elapsed(
    clock: RecordingClock,
    active: bool,
    class: Option<String>,
    #[props(default = TextType::Body)] r#type: TextType,
    #[props(default = TextColor::Primary)] color: TextColor,
    weight: Option<TextWeight>,
) -> Element {
    let ticking = active && clock.paused_since.is_none();
    let start_time = time::parse(&clock.started_at).map(|ms| ms + (clock.paused_seconds.0 * 1000.0) as i64);
    rsx! {
        Text { r#type, color, weight, has_tabular_numbers: true, class: classes!("mt-timer", class),
            if ticking {
                Timer { format: TimerFormat::Clock, start_time, r#type: TextLook::Inherit, color: InkColor::Inherit }
            } else {
                time { {clock_text(elapsed_seconds(&clock, time::now_ms() as f64))} }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use jskit::{Value, json};
    use serde::Deserialize;

    use super::*;

    #[derive(Deserialize)]
    struct Case {
        bars: usize,
        steps: Vec<(String, Value, Option<bool>, Vec<f64>, Vec<f64>)>,
    }

    #[test]
    fn 막대가_원본과_같은_값으로_움직인다() {
        let golden = json::parse(include_str!("../tests/golden/logic.json")).unwrap();
        for case in Vec::<Case>::deserialize(&golden["levels"]).unwrap() {
            let mut levels = Levels::new(Look { bars: case.bars, height: 24.0, bar_width: 2.0, active: true, reduced: false });
            for (turn, (name, value, moving, targets, shown)) in case.steps.into_iter().enumerate() {
                let look = levels.look;
                let moved = match name.as_str() {
                    "bars" => {
                        levels.set_look(Look { bars: usize::deserialize(value).unwrap(), ..look });
                        None
                    }
                    "reduced" => {
                        levels.set_look(Look { reduced: bool::deserialize(value).unwrap(), ..look });
                        None
                    }
                    "heard" => {
                        levels.heard(f64::deserialize(value).unwrap());
                        None
                    }
                    _ => Some(levels.step()),
                };
                assert_eq!((moved, &levels.targets, &levels.shown), (moving, &targets, &shown), "{turn} {name}");
            }
        }
    }
}
