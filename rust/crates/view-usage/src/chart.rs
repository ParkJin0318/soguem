use jskit::num;
use shared_protocol::{UsageDayValue, UsageSeriesValue};
use ui_base::prelude::*;
use ui_kit::chart::use_width;

use crate::format::amount_label;

const HEIGHT: f64 = 216.0;
const MARGIN_TOP: f64 = 8.0;
const MARGIN_RIGHT: f64 = 16.0;
const MARGIN_BOTTOM: f64 = 24.0;
const MARGIN_LEFT: f64 = 44.0;
const BAR_MAX: f64 = 24.0;
const GAP: f64 = 2.0;
const RADIUS: f64 = 4.0;
const LABEL_WIDTH: f64 = 44.0;
const TOOLTIP_WIDTH: f64 = 208.0;
const TOOLTIP_GAP: f64 = 4.0;

pub fn axis_ticks(max: f64) -> Vec<f64> {
    if max.is_nan() || max <= 0.0 {
        return vec![0.0];
    }
    let rough = max / 4.0;
    let power = 10f64.powi(rough.log10().floor() as i32);
    let step = [1.0, 2.0, 5.0, 10.0].map(|multiple| multiple * power).into_iter().find(|candidate| *candidate >= rough).unwrap_or(10.0 * power).max(1.0);
    (0..=(max / step).ceil() as i64).map(|index| index as f64 * step).collect()
}

pub fn short_day(date: &str) -> String {
    let mut parts = date.split('-').skip(1).map(|part| part.parse::<i64>().unwrap_or(0));
    format!("{}/{}", parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

pub fn rounded_top(x: f64, y: f64, width: f64, height: f64) -> String {
    let radius = RADIUS.min(width / 2.0).min(height);
    let [left, right, top, bottom, inner_left, inner_right, shoulder] =
        [x, x + width, y, y + height, x + radius, x + width - radius, y + radius].map(num::to_string);
    format!("M{left},{bottom}V{shoulder}Q{left},{top} {inner_left},{top}H{inner_right}Q{right},{top} {right},{shoulder}V{bottom}Z")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub id: String,
    pub slot: i64,
    pub bottom: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plot {
    pub width: f64,
    pub height: f64,
    pub band: f64,
    pub bar: f64,
    pub baseline: f64,
    pub top: f64,
    pub count: usize,
    pub label_every: usize,
}

impl Plot {
    pub fn new(width: f64, count: usize, top: f64) -> Self {
        let plot_width = (width - MARGIN_LEFT - MARGIN_RIGHT).max(0.0);
        let height = HEIGHT - MARGIN_TOP - MARGIN_BOTTOM;
        let band = if count == 0 { 0.0 } else { plot_width / count as f64 };
        Plot {
            width,
            height,
            band,
            bar: (band - GAP * 2.0).clamp(1.0, BAR_MAX),
            baseline: MARGIN_TOP + height,
            top,
            count,
            label_every: (count as f64 / (plot_width / LABEL_WIDTH).floor().max(2.0)).ceil().max(1.0) as usize,
        }
    }

    pub fn y(&self, value: f64) -> f64 {
        if self.top == 0.0 { self.baseline } else { self.baseline - (value / self.top) * self.height }
    }

    pub fn day_at(&self, x: f64) -> Option<usize> {
        let index = ((x - MARGIN_LEFT) / self.band).floor();
        (index >= 0.0 && index < self.count as f64).then_some(index as usize)
    }

    pub fn bar_x(&self, index: usize) -> f64 {
        MARGIN_LEFT + self.band * index as f64 + (self.band - self.bar) / 2.0
    }

    pub fn tooltip_left(&self, active: usize) -> f64 {
        let edge = MARGIN_LEFT + self.band * (active as f64 + 1.0) + TOOLTIP_GAP;
        let left = if edge + TOOLTIP_WIDTH <= self.width { edge } else { edge - self.band - TOOLTIP_GAP * 2.0 - TOOLTIP_WIDTH };
        left.max(0.0)
    }

    pub fn has_label(&self, index: usize) -> bool {
        (self.count - 1 - index).is_multiple_of(self.label_every)
    }

    pub fn segments(&self, values: &[i64], series: &[UsageSeriesValue]) -> Vec<Segment> {
        let mut stacked = 0.0;
        let mut segments = Vec::new();
        for (column, value) in values.iter().enumerate() {
            let bottom = self.y(stacked);
            stacked += *value as f64;
            let height = bottom - self.y(stacked);
            if height < 0.5 {
                continue;
            }
            let entry = series.get(column);
            segments.push(Segment {
                id: entry.map_or_else(|| column.to_string(), |entry| entry.id.clone()),
                slot: entry.map_or(0, |entry| entry.slot),
                bottom,
                height,
            });
        }
        segments
    }
}

pub fn moved_day(key: &Key, active: Option<usize>, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let from = active.unwrap_or(last);
    match key {
        Key::ArrowLeft => Some(from.saturating_sub(1)),
        Key::ArrowRight => Some(last.min(from + 1)),
        Key::Home => Some(0),
        Key::End => Some(last),
        _ => None,
    }
}

#[component]
pub fn Legend(series: Vec<UsageSeriesValue>) -> Element {
    if series.len() < 2 {
        return rsx! {};
    }
    rsx! {
        ul { class: "us-legend", "aria-label": t!("Legend"),
            for entry in series {
                li { key: "{entry.id}",
                    span { class: "us-swatch", "data-slot": "{entry.slot}", "aria-hidden": "true" }
                    "{entry.label}"
                }
            }
        }
    }
}

fn bars(plot: &Plot, index: usize, day: &UsageDayValue, series: &[UsageSeriesValue]) -> Element {
    let segments = plot.segments(&day.values, series);
    let count = segments.len();
    let x = plot.bar_x(index);
    rsx! {
        g { key: "{day.date}",
            for (order , segment) in segments.into_iter().enumerate() {
                {segment_shape(x, plot.bar, segment, order, order + 1 == count)}
            }
            if plot.has_label(index) {
                text { x: MARGIN_LEFT + plot.band * (index as f64 + 0.5), y: HEIGHT - 6.0, text_anchor: "middle", class: "us-tick", {short_day(&day.date)} }
            }
        }
    }
}

fn segment_shape(x: f64, width: f64, segment: Segment, order: usize, is_top: bool) -> Element {
    let gap = if order > 0 && segment.height > GAP + 1.0 { GAP } else { 0.0 };
    let height = segment.height - gap;
    let y = segment.bottom - segment.height;
    if is_top {
        return rsx! {
            path { key: "{segment.id}", d: rounded_top(x, y, width, height), class: "us-seg", "data-slot": "{segment.slot}" }
        };
    }
    rsx! {
        rect { key: "{segment.id}", x, y, width, height, class: "us-seg", "data-slot": "{segment.slot}" }
    }
}

#[component]
pub fn DailyChart(days: Vec<UsageDayValue>, series: Vec<UsageSeriesValue>) -> Element {
    let (root, width) = use_width();
    let frame = use_element();
    let mut active = use_signal(|| None::<usize>);
    let count = days.len();

    let ticks = axis_ticks(days.iter().map(|day| day.total as f64).fold(0.0, f64::max));
    let plot = Plot::new(width, count, ticks.last().copied().unwrap_or(0.0));

    let mut set_active = move |next: Option<usize>| {
        if *active.peek() != next {
            active.set(next);
        }
    };
    let pick = move |event: PointerEvent| {
        if plot.band == 0.0 {
            return;
        }
        let (x, _) = event.point();
        let left = frame.element().map_or(0.0, |frame| frame.get_bounding_client_rect().left());
        set_active(plot.day_at(x - left));
    };
    let on_key_down = move |event: KeyboardEvent| {
        if count == 0 {
            return;
        }
        let key = event.key();
        if key == Key::Escape {
            set_active(None);
        }
        let next = moved_day(&key, *active.peek(), count);
        if next.is_some() {
            event.prevent_default();
            set_active(next);
        }
    };
    let on_focus = move |_| {
        let current = *active.peek();
        set_active(current.or(count.checked_sub(1)));
    };

    let shown = active().and_then(|index| days.get(index).map(|day| (index, day.clone())));
    rsx! {
        div {
            class: "us-chart",
            tabindex: 0,
            role: "group",
            "aria-label": t!("Daily token chart. Use the Left and Right arrow keys to move between days."),
            onmounted: root.mount(),
            onkeydown: on_key_down,
            onfocusin: on_focus,
            onfocusout: move |_| set_active(None),
            if width > 0.0 {
                svg {
                    width,
                    height: HEIGHT,
                    class: "us-chart-plot",
                    "aria-hidden": "true",
                    onmounted: frame.mount(),
                    onpointermove: pick,
                    onpointerleave: move |_| set_active(None),
                    for tick in ticks {
                        g { key: "{tick}",
                            line {
                                x1: MARGIN_LEFT,
                                x2: width - MARGIN_RIGHT,
                                y1: plot.y(tick),
                                y2: plot.y(tick),
                                class: if tick == 0.0 { "us-axis" } else { "us-grid" },
                            }
                            text { x: MARGIN_LEFT - 8.0, y: plot.y(tick), dy: "0.32em", text_anchor: "end", class: "us-tick", {amount_label(tick)} }
                        }
                    }
                    if let Some(active) = active() {
                        rect { x: MARGIN_LEFT + plot.band * active as f64, y: MARGIN_TOP, width: plot.band, height: plot.height, class: "us-chart-band" }
                    }
                    for (index , day) in days.iter().enumerate() {
                        {bars(&plot, index, day, &series)}
                    }
                }
            }
            if let Some((index, day)) = shown {
                div { class: "us-tooltip", role: "status", style: tooltip_style(plot.tooltip_left(index)),
                    div { class: "us-tooltip-head",
                        span { "{day.label}" }
                        span { class: "us-num", if day.total == 0 { {t!("No usage")} } else { {amount_label(day.total as f64)} } }
                    }
                    for (column , entry) in series.iter().enumerate() {
                        if let Some(value) = day.values.get(column).copied().filter(|value| *value != 0 && day.total > 0) {
                            div { key: "{entry.id}", class: "us-tooltip-row",
                                span { class: "us-swatch", "data-slot": "{entry.slot}", "aria-hidden": "true" }
                                span { class: "us-tooltip-name", "{entry.label}" }
                                span { class: "us-num", {amount_label(value as f64)} }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn tooltip_style(left: f64) -> String {
    format!("left: {}px; width: {}px;", num::to_string(left), num::to_string(TOOLTIP_WIDTH))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(count: i64) -> Vec<UsageSeriesValue> {
        (1..=count).map(|slot| UsageSeriesValue { id: format!("m{slot}"), label: format!("모델 {slot}"), slot }).collect()
    }

    #[test]
    fn 눈금은_1_2_5_배수로_네_칸쯤_나뉜다() {
        assert_eq!(axis_ticks(0.0), [0.0]);
        assert_eq!(axis_ticks(f64::NAN), [0.0]);
        assert_eq!(axis_ticks(1.0), [0.0, 1.0]);
        assert_eq!(axis_ticks(3.0), [0.0, 1.0, 2.0, 3.0]);
        assert_eq!(axis_ticks(100.0), [0.0, 50.0, 100.0]);
        assert_eq!(axis_ticks(4000.0), [0.0, 1000.0, 2000.0, 3000.0, 4000.0]);
        assert_eq!(axis_ticks(93_400_000.0), [0.0, 50_000_000.0, 100_000_000.0]);
    }

    #[test]
    fn 날짜는_월과_날만_남긴다() {
        assert_eq!(short_day("2026-11-07"), "11/7");
        assert_eq!(short_day("2026-01-30"), "1/30");
    }

    #[test]
    fn 막대_위쪽만_둥글고_낮은_막대는_반지름이_준다() {
        assert_eq!(rounded_top(10.0, 20.0, 24.0, 50.0), "M10,70V24Q10,20 14,20H30Q34,20 34,24V70Z");
        assert_eq!(rounded_top(10.0, 20.0, 24.0, 1.5), "M10,21.5V21.5Q10,20 11.5,20H32.5Q34,20 34,21.5V21.5Z");
    }

    #[test]
    fn 막대_폭과_날짜_간격은_그림_폭을_따른다() {
        let wide = Plot::new(760.0, 7, 100.0);
        assert_eq!((wide.band, wide.bar, wide.label_every), (100.0, 24.0, 1));
        let narrow = Plot::new(260.0, 30, 100.0);
        assert_eq!((narrow.bar, narrow.label_every), (2.666666666666667, 8));
        assert_eq!((0..30).filter(|index| narrow.has_label(*index)).collect::<Vec<_>>(), [5, 13, 21, 29]);
        assert_eq!(Plot::new(0.0, 0, 0.0).band, 0.0);
    }

    #[test]
    fn 가리킨_자리의_날을_찾는다() {
        let plot = Plot::new(760.0, 7, 100.0);
        assert_eq!([43.0, 44.0, 143.9, 144.0, 743.9, 744.0].map(|x| plot.day_at(x)), [None, Some(0), Some(0), Some(1), Some(6), None]);
    }

    #[test]
    fn 오른쪽에_자리가_없으면_말풍선을_왼쪽에_둔다() {
        let plot = Plot::new(760.0, 7, 100.0);
        assert_eq!(plot.tooltip_left(0), 148.0);
        assert_eq!(plot.tooltip_left(6), 432.0);
        assert_eq!(Plot::new(200.0, 1, 100.0).tooltip_left(0), 0.0);
    }

    #[test]
    fn 반_픽셀보다_낮은_조각은_그리지_않는다() {
        let plot = Plot::new(760.0, 7, 184.0);
        let segments = plot.segments(&[100, 0, 50], &series(2));
        assert_eq!(
            segments,
            [Segment { id: "m1".into(), slot: 1, bottom: 192.0, height: 100.0 }, Segment { id: "2".into(), slot: 0, bottom: 92.0, height: 50.0 }]
        );
    }

    #[test]
    fn 화살표로_날을_옮긴다() {
        assert_eq!(moved_day(&Key::ArrowLeft, None, 7), Some(5));
        assert_eq!(moved_day(&Key::ArrowLeft, Some(0), 7), Some(0));
        assert_eq!(moved_day(&Key::ArrowRight, Some(6), 7), Some(6));
        assert_eq!(moved_day(&Key::Home, Some(3), 7), Some(0));
        assert_eq!(moved_day(&Key::End, Some(3), 7), Some(6));
        assert_eq!(moved_day(&Key::Enter, Some(3), 7), None);
        assert_eq!(moved_day(&Key::Home, None, 0), None);
    }
}
