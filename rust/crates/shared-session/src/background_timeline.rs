use indexmap::{IndexMap, IndexSet};
use jskit::num::{round, to_fixed};
use serde::{Deserialize, Serialize};
use shared_base::{clock_text, t};

use crate::background_work::{BackgroundTaskList, BackgroundWorkRow, BackgroundWorkSpan, BackgroundWorkState};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineBar {
    pub id: String,
    #[serde(default, rename = "toolUseID", skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
    pub opens_transcript: bool,
    pub title: String,
    pub badge: String,
    pub state: BackgroundWorkState,
    pub depth: i64,
    pub from: f64,
    pub to: f64,
    pub duration: String,
    pub hint: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimelineTick {
    pub at: f64,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelineLegendEntry {
    pub state: BackgroundWorkState,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundTimeline {
    pub bars: Vec<TimelineBar>,
    pub ticks: Vec<TimelineTick>,
    pub gaps: Vec<TimelineTick>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<f64>,
    pub seconds: f64,
    pub axis_seconds: f64,
    pub peak: i64,
    pub hidden: i64,
    pub summary: String,
    pub legend: Vec<TimelineLegendEntry>,
}

const GAP_FOLD_MS: f64 = 5.0 * 60_000.0;
const GAP_SHARE: f64 = 0.04;
const LONGEST_TICK_STEP: f64 = 10800.0;
const TICK_STEPS: [f64; 15] = [1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 900.0, 1800.0, 3600.0, 7200.0, LONGEST_TICK_STEP];
const TICK_TARGET: f64 = 5.0;

fn state_label(state: BackgroundWorkState) -> String {
    match state {
        BackgroundWorkState::Running => t!("Running"),
        BackgroundWorkState::Done => t!("Done"),
        BackgroundWorkState::Stopped => t!("Stopped"),
        BackgroundWorkState::Failed => t!("Failed"),
    }
}

#[derive(Clone, Copy)]
struct Segment {
    start: f64,
    end: f64,
    folded: bool,
}

struct Drawable<'a> {
    row: &'a BackgroundWorkRow,
    start: f64,
    end: f64,
}

pub fn elapsed_label(seconds: f64) -> String {
    clock_text(round(seconds))
}

pub fn span_label(seconds: f64) -> String {
    if seconds < 10.0 {
        return t!("{tenths}s", tenths = to_fixed(round(seconds * 10.0) / 10.0, 1));
    }
    let total = round(seconds) as i64;
    if total < 60 {
        t!("{total}s", total = total)
    } else if total < 3600 {
        t!("{total}m {total2}s", total = total / 60, total2 = total % 60)
    } else {
        t!("{total}h {total2}m", total = total / 3600, total2 = total % 3600 / 60)
    }
}

fn tree_order<'a, 'b>(rows: &'b [Drawable<'a>]) -> Vec<(&'b Drawable<'a>, i64)> {
    let tool_ids: IndexSet<&str> = rows.iter().filter_map(|drawable| drawable.row.tool_use_id.as_deref()).collect();
    let mut sorted: Vec<&Drawable> = rows.iter().collect();
    sorted.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut children: IndexMap<Option<&str>, Vec<&Drawable>> = IndexMap::new();
    for drawable in sorted {
        let parent = drawable.row.parent_tool_use_id.as_deref().filter(|id| tool_ids.contains(id));
        children.entry(parent).or_default().push(drawable);
    }
    let mut out = Vec::with_capacity(rows.len());
    let mut pending: Vec<(&Drawable, i64)> = children.swap_remove(&None).unwrap_or_default().into_iter().rev().map(|drawable| (drawable, 0)).collect();
    while let Some((drawable, depth)) = pending.pop() {
        out.push((drawable, depth));
        if let Some(id) = drawable.row.tool_use_id.as_deref() {
            pending.extend(children.swap_remove(&Some(id)).unwrap_or_default().into_iter().rev().map(|child| (child, depth + 1)));
        }
    }
    out
}

fn segments(rows: &[Drawable]) -> Vec<Segment> {
    let mut sorted: Vec<(f64, f64)> = rows.iter().map(|drawable| (drawable.start, drawable.end)).collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut result: Vec<Segment> = Vec::new();
    for (start, end) in sorted {
        if let Some(last) = result.last_mut() {
            if start <= last.end {
                last.end = last.end.max(end);
                continue;
            }
            let gap_start = last.end;
            result.push(Segment { start: gap_start, end: start, folded: start - gap_start > GAP_FOLD_MS });
        }
        result.push(Segment { start, end, folded: false });
    }
    result
}

struct Axis {
    parts: Vec<Segment>,
    fold_length: f64,
    visual: f64,
}

impl Axis {
    fn length(&self, part: &Segment) -> f64 {
        if part.folded { self.fold_length } else { part.end - part.start }
    }

    fn place(&self, at: f64) -> f64 {
        let mut offset = 0.0;
        for part in &self.parts {
            let length = self.length(part);
            if at <= part.end {
                let inside = if part.end == part.start { 0.0 } else { (at.max(part.start) - part.start) / (part.end - part.start) };
                return ((offset + inside * length) / self.visual).min(1.0);
            }
            offset += length;
        }
        1.0
    }
}

fn axis_ticks(axis: &Axis, origin: f64, step: f64) -> Vec<TimelineTick> {
    let mut ticks: Vec<TimelineTick> = Vec::new();
    for part in axis.parts.iter().filter(|part| !part.folded) {
        let mut at = origin + ((part.start - origin) / step).ceil() * step;
        while at <= part.end {
            let label = elapsed_label((at - origin) / 1000.0);
            if ticks.last().is_none_or(|tick| tick.label != label) {
                ticks.push(TimelineTick { at: axis.place(at), label });
            }
            at += step;
        }
    }
    ticks
}

fn peak_of(rows: &[Drawable]) -> i64 {
    let mut edges: Vec<(f64, i64)> = rows.iter().flat_map(|drawable| [(drawable.start, 1), (drawable.end, -1)]).collect();
    edges.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut running = 0;
    edges.iter().fold(0, |peak, edge| {
        running += edge.1;
        peak.max(running)
    })
}

pub fn background_timeline(list: &BackgroundTaskList, now: i64, min_step_seconds: impl Into<Option<f64>>) -> Option<BackgroundTimeline> {
    let min_step_seconds = min_step_seconds.into();
    let now = now as f64;
    let drawable: Vec<Drawable> = list
        .running
        .iter()
        .chain(&list.finished)
        .filter_map(|row| {
            let BackgroundWorkSpan { start, end } = row.span?;
            let start = start as f64;
            Some(Drawable { row, start, end: end.map_or(now, |end| end as f64).max(start) })
        })
        .collect();
    let parts = segments(&drawable);
    let origin = parts.first()?.start;
    let last = parts.last()?.end;
    let open: f64 = parts.iter().filter(|part| !part.folded).map(|part| part.end - part.start).sum();
    let open_length = open.max(1000.0);
    let fold_length = open_length * GAP_SHARE;
    let mut axis = Axis { parts, fold_length, visual: open_length };
    let visual = axis.parts.iter().fold(0.0, |sum, part| sum + axis.length(part));
    if visual > 0.0 {
        axis.visual = visual;
    }

    let fits = |candidate: f64| match min_step_seconds {
        Some(least) => candidate >= least,
        None => open_length / 1000.0 / candidate <= TICK_TARGET,
    };
    let step = TICK_STEPS.into_iter().find(|candidate| fits(*candidate)).unwrap_or(LONGEST_TICK_STEP) * 1000.0;
    let ticks = axis_ticks(&axis, origin, step);
    let gaps = axis
        .parts
        .iter()
        .filter(|part| part.folded)
        .map(|part| TimelineTick { at: axis.place(part.start) + fold_length / axis.visual / 2.0, label: span_label((part.end - part.start) / 1000.0) })
        .collect();

    let bars: Vec<TimelineBar> = tree_order(&drawable)
        .into_iter()
        .map(|(Drawable { row, start, end }, depth)| {
            let duration = span_label((end - start) / 1000.0);
            let started = t!("Started at {start}", start = elapsed_label((start - origin) / 1000.0));
            TimelineBar {
                id: row.id.clone(),
                tool_use_id: row.tool_use_id.clone(),
                opens_transcript: row.opens_transcript,
                title: row.title.clone(),
                badge: row.badge.clone(),
                state: row.state,
                depth,
                from: axis.place(*start),
                to: axis.place(*end),
                hint: [row.badge.as_str(), &state_label(row.state), &started, &duration].join(" · "),
                duration,
            }
        })
        .collect();

    let peak = peak_of(&drawable);
    let seconds = (last - origin) / 1000.0;
    let mut summary = vec![t!("{barsCount, plural, one {# task} other {# tasks}}", barsCount = bars.len())];
    if peak > 1 {
        summary.push(t!("Up to {peak} at once", peak = peak));
    }
    summary.push(span_label(seconds));
    let legend = BackgroundWorkState::ALL
        .iter()
        .filter(|state| bars.iter().any(|bar| bar.state == **state))
        .map(|state| TimelineLegendEntry { state: *state, label: state_label(*state) })
        .collect();
    Some(BackgroundTimeline {
        ticks,
        gaps,
        now: list.running.iter().any(|row| row.span.is_some()).then(|| axis.place(now)),
        seconds,
        axis_seconds: axis.visual / 1000.0,
        peak,
        hidden: (list.running.len() + list.finished.len() - drawable.len()) as i64,
        summary: summary.join(" · "),
        legend,
        bars,
    })
}
