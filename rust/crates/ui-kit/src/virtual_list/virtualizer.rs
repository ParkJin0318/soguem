use std::collections::HashMap;

jskit::string_enum! {
    #[derive(Default)]
    pub enum ScrollAlign { #[default] Center = "center", Auto = "auto" }
}

pub trait Viewport {
    fn max_offset(&self) -> f64;
    fn scroll_to(&self, offset: f64);
}

fn nearest(starts: &[f64], offset: f64) -> usize {
    let (mut low, mut high) = (0, starts.len());
    while low < high {
        let middle = (low + high - 1) / 2;
        if starts[middle] < offset {
            low = middle + 1;
        } else if starts[middle] > offset {
            high = middle;
        } else {
            return middle;
        }
    }
    low.saturating_sub(1)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub index: usize,
    pub start: f64,
    pub size: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Effects {
    pub render: bool,
    pub frame: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Direction {
    Forward,
    Backward,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Align {
    Start,
    Center,
    End,
    Auto,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Report {
    Spurious,
    ReadBack,
    ClampedReadBack,
    ClampedEcho,
    RestEcho,
    External,
}

#[derive(Clone, Debug)]
struct PendingWrite {
    target: f64,
    low_maxes: Vec<f64>,
}

#[derive(Clone, Copy, Debug)]
struct Clamped {
    target: f64,
    max_at_write: f64,
}

#[derive(Clone, Copy, Debug)]
struct Command {
    index: usize,
    align: Align,
    started_at: f64,
    last_target: f64,
    stable_frames: u32,
}

const MAX_RECONCILE_MS: f64 = 5000.0;
const STABLE_FRAMES: u32 = 2;
const READ_BACK: f64 = 1.5;

fn approx_equal(a: f64, b: f64) -> bool {
    (a - b).abs() < 1.01
}

#[derive(Default)]
pub struct Virtualizer {
    keys: Vec<String>,
    estimates: Vec<f64>,
    overscan: usize,
    margin: f64,
    kept: Vec<usize>,
    sizes: HashMap<String, f64>,
    starts: Vec<f64>,
    built: Vec<f64>,
    pending: Vec<(usize, f64)>,
    dirty: Option<usize>,
    batch_moved: Option<bool>,
    attached: bool,
    height: f64,
    offset: f64,
    scrolling: bool,
    direction: Option<Direction>,
    range: Option<(usize, usize)>,
    hold: f64,
    overscrolled: bool,
    trailing: f64,
    drawn_end: Option<f64>,
    write: Option<PendingWrite>,
    own_write_at: Option<f64>,
    clamped: Option<Clamped>,
    command: Option<Command>,
    effects: Effects,
}

impl Virtualizer {
    pub fn new() -> Self {
        Virtualizer::default()
    }

    pub fn starting(margin: f64, offset: f64, sizes: impl IntoIterator<Item = (String, f64)>) -> Self {
        Virtualizer { margin, offset, sizes: sizes.into_iter().collect(), ..Virtualizer::default() }
    }

    pub fn set_rows(&mut self, keys: Vec<String>, estimates: Vec<f64>, overscan: usize) {
        self.keys = keys;
        self.estimates = estimates;
        self.overscan = overscan;
        self.dirty = Some(0);
    }

    pub fn splice_rows(&mut self, from: usize, keys: impl IntoIterator<Item = String>, estimates: impl IntoIterator<Item = f64>, overscan: usize) {
        self.keys.truncate(from);
        self.keys.extend(keys);
        self.estimates.truncate(from);
        self.estimates.extend(estimates);
        self.overscan = overscan;
        self.dirty = Some(self.dirty.map_or(from, |dirty| dirty.min(from)));
    }

    pub fn keep(&mut self, indexes: Vec<usize>) {
        self.kept = indexes;
    }

    pub fn row_at(&mut self, offset: f64) -> Option<(&str, f64)> {
        self.layout();
        let index = nearest(&self.starts, offset);
        self.keys.get(index).map(|key| (key.as_str(), self.starts[index]))
    }

    pub fn measured(&self) -> impl Iterator<Item = (&str, f64)> {
        self.keys.iter().filter_map(|key| self.sizes.get(key).map(|size| (key.as_str(), *size)))
    }

    pub fn count(&self) -> usize {
        self.keys.len()
    }

    pub fn offset(&self) -> f64 {
        self.offset
    }

    pub fn is_measured(&self, index: usize) -> bool {
        self.keys.get(index).is_some_and(|key| self.sizes.contains_key(key))
    }

    pub fn measures_on_mount(&self) -> bool {
        !self.scrolling || self.command.is_some()
    }

    pub fn take_effects(&mut self) -> Effects {
        std::mem::take(&mut self.effects)
    }

    fn layout(&mut self) {
        let Some(from) = self.dirty.take() else { return };
        self.pending.clear();
        let count = self.keys.len();
        self.starts.resize(count, 0.0);
        self.built.resize(count, 0.0);
        let mut start = match from {
            0 => self.margin,
            from => self.starts[from - 1] + self.built[from - 1],
        };
        for index in from..count {
            let size = self.sizes.get(&self.keys[index]).copied().unwrap_or(self.estimates[index]);
            self.starts[index] = start;
            self.built[index] = size;
            start += size;
        }
    }

    fn layout_total(&mut self) -> f64 {
        self.layout();
        match self.starts.last() {
            Some(start) => (start + self.built[self.built.len() - 1] - self.margin).max(0.0),
            None => 0.0,
        }
    }

    pub fn total(&mut self) -> f64 {
        let total = (self.layout_total() - self.hold).max(0.0);
        self.drawn_end = Some(total + self.margin);
        total
    }

    fn find_range(&mut self) -> Option<(usize, usize)> {
        let total = self.layout_total();
        if self.starts.is_empty() || self.height == 0.0 {
            return None;
        }
        let last = self.starts.len() - 1;
        if last == 0 {
            return Some((0, 0));
        }
        let max = (total + self.margin + self.trailing - self.height).max(0.0);
        let offset = self.offset.min(max);
        let first = nearest(&self.starts, offset);
        let mut end = first;
        while end < last && self.starts[end] + self.built[end] < offset + self.height {
            end += 1;
        }
        Some((first, end))
    }

    pub fn placed(&mut self) -> Vec<Placed> {
        self.range = self.find_range();
        let Some((first, end)) = self.range else { return Vec::new() };
        let from = first.saturating_sub(self.overscan);
        let to = (end + self.overscan).min(self.starts.len() - 1);
        let kept = self.kept.iter().copied().filter(|index| *index < self.starts.len() && !(from..=to).contains(index));
        let mut indexes: Vec<usize> = (from..=to).chain(kept).collect();
        indexes.sort_unstable();
        indexes.into_iter().map(|index| Placed { index, start: self.starts[index] - self.hold, size: self.built[index] }).collect()
    }

    fn notify_range(&mut self) {
        let range = self.find_range();
        if range != self.range {
            self.range = range;
            self.effects.render = true;
        }
    }

    pub fn attach(&mut self, view: &dyn Viewport) {
        self.attached = true;
        self.scroll(self.offset, view);
        self.read_trailing(view.max_offset());
        self.notify_range();
    }

    pub fn resized(&mut self, height: f64) {
        self.height = height.round();
        self.notify_range();
    }

    pub fn committed(&mut self, view: &dyn Viewport) {
        self.note_clamp_max(view);
        self.flush_hold(view);
        self.retry_clamped(view);
    }

    pub fn scrolled(&mut self, element_offset: f64, scrolling: bool, view: &dyn Viewport) {
        let element_max = scrolling.then(|| view.max_offset());
        if let Some(max) = element_max {
            self.read_trailing(max);
        }
        self.overscrolled = element_offset < 0.0 || element_max.is_some_and(|max| element_offset > max + 1.0);
        let mut offset = element_offset + self.hold;
        let report = self.classify(offset, scrolling, element_max);
        match report {
            Report::Spurious => return,
            Report::ReadBack => offset = self.write.as_ref().map_or(offset, |write| write.target),
            Report::ClampedReadBack => {
                let max = view.max_offset() + self.hold;
                if let Some(command) = self.command.as_mut().filter(|_| offset < max - READ_BACK) {
                    command.last_target = offset;
                }
            }
            _ => {
                if self.retires(report, offset, view) {
                    self.command = None;
                }
            }
        }
        self.write = None;
        match report {
            Report::ReadBack | Report::ClampedReadBack | Report::ClampedEcho => self.own_write_at = Some(offset),
            Report::RestEcho => {}
            _ => self.own_write_at = None,
        }
        if self.clamped.is_some_and(|clamped| (offset - clamped.max_at_write).abs() >= READ_BACK) {
            self.clamped = None;
        }
        self.direction = match (scrolling, offset - self.offset) {
            (false, _) => None,
            (true, 0.0) => self.direction,
            (true, moved) if moved > 0.0 => Some(Direction::Forward),
            _ => Some(Direction::Backward),
        };
        self.offset = offset;
        self.scrolling = scrolling;
        self.flush_hold(view);
        if self.command.is_some() {
            self.effects.frame = true;
        }
        self.notify_range();
    }

    fn classify(&self, offset: f64, scrolling: bool, element_max: Option<f64>) -> Report {
        let near = |at: f64| (offset - at).abs() < READ_BACK;
        if scrolling && self.write.is_none() && offset == self.offset {
            return Report::Spurious;
        }
        if let Some(write) = &self.write {
            if near(write.target) {
                return Report::ReadBack;
            }
            let clamped = element_max.is_some_and(|max| write.target > max + self.hold + 0.5 && near(max + self.hold));
            if clamped || write.low_maxes.iter().any(|max| near(*max)) {
                return Report::ClampedReadBack;
            }
        }
        if self.clamped.is_some_and(|clamped| near(clamped.max_at_write)) {
            return Report::ClampedEcho;
        }
        if !scrolling && self.own_write_at.is_some_and(near) {
            return Report::RestEcho;
        }
        Report::External
    }

    fn retires(&mut self, report: Report, offset: f64, view: &dyn Viewport) -> bool {
        let Some(command) = self.command else { return false };
        if approx_equal(offset, command.last_target) {
            return false;
        }
        let target = self.command_target(command, view);
        !approx_equal(offset, target) && (report != Report::RestEcho || target == command.last_target) && report != Report::ClampedEcho
    }

    pub fn begin_batch(&mut self) {
        self.batch_moved = Some(false);
    }

    pub fn end_batch(&mut self, view: &dyn Viewport) {
        self.batch_moved = None;
        if self.dirty.is_some() {
            self.effects.render = true;
            self.committed(view);
        }
    }

    pub fn resize_row(&mut self, index: usize, size: f64, view: &dyn Viewport) {
        if index >= self.keys.len() {
            return;
        }
        if self.starts.len() != self.keys.len() {
            self.layout();
        }
        let shift = match self.batch_moved {
            Some(true) => self.pending.iter().filter(|(at, _)| *at < index).map(|(_, delta)| delta).sum(),
            _ => 0.0,
        };
        let start = self.starts[index] + shift;
        let known = self.sizes.get(&self.keys[index]).copied();
        let before = known.unwrap_or(self.built[index]);
        let delta = size - before;
        if delta == 0.0 {
            return;
        }
        let adjusts = match known {
            None => start < self.offset,
            Some(_) => start + before <= self.offset && self.direction != Some(Direction::Backward),
        };
        self.dirty = Some(self.dirty.map_or(index, |dirty| dirty.min(index)));
        self.sizes.insert(self.keys[index].clone(), size);
        self.pending.push((index, delta));
        if adjusts && !self.awaits_read_back() {
            self.adjust(delta, view);
            if let Some(moved) = &mut self.batch_moved {
                *moved = true;
            }
        }
        if self.batch_moved.is_none() {
            self.effects.render = true;
            self.committed(view);
        }
    }

    fn adjust(&mut self, delta: f64, view: &dyn Viewport) {
        if self.overscrolled {
            self.hold += delta;
            self.offset += delta;
            return;
        }
        let target = self.offset + delta;
        self.clamped = self.clamped_by(target, view);
        self.scroll(target, view);
        self.offset = target.max(0.0);
    }

    fn scroll(&mut self, target: f64, view: &dyn Viewport) {
        self.write = Some(PendingWrite { target, low_maxes: Vec::new() });
        view.scroll_to(target - self.hold);
    }

    fn clamped_by(&self, target: f64, view: &dyn Viewport) -> Option<Clamped> {
        let max_at_write = view.max_offset() + self.hold;
        (target > max_at_write + 0.5).then_some(Clamped { target, max_at_write })
    }

    fn written_offset(&self) -> Option<f64> {
        self.command?;
        self.write.as_ref().map(|write| write.target)
    }

    fn awaits_read_back(&self) -> bool {
        self.written_offset().is_some_and(|written| !approx_equal(written, self.offset))
    }

    fn note_clamp_max(&mut self, view: &dyn Viewport) {
        if !self.awaits_read_back() {
            return;
        }
        let max = view.max_offset().max(0.0) + self.hold;
        if let Some(write) = self.write.as_mut().filter(|write| max < write.target && write.low_maxes.last() != Some(&max)) {
            write.low_maxes.push(max);
        }
    }

    fn flush_hold(&mut self, view: &dyn Viewport) {
        if self.hold == 0.0 || !self.attached || self.overscrolled {
            return;
        }
        self.hold = 0.0;
        self.offset = self.offset.max(0.0);
        self.effects.render = true;
        let target = self.written_offset().unwrap_or(self.offset);
        self.clamped = self.clamped_by(target, view);
        self.scroll(target, view);
    }

    fn retry_clamped(&mut self, view: &dyn Viewport) {
        let Some(Clamped { target, max_at_write }) = self.clamped.filter(|_| self.attached && !self.overscrolled) else { return };
        let max = view.max_offset() + self.hold;
        if max > max_at_write + 0.5 {
            self.clamped = (target > max + 0.5).then_some(Clamped { target, max_at_write: max });
            self.scroll(target, view);
        }
    }

    fn read_trailing(&mut self, element_max: f64) {
        self.trailing = self.drawn_end.map_or(0.0, |end| (element_max + self.height - end).max(0.0));
    }

    fn offset_for(&mut self, index: usize, align: Align, view: &dyn Viewport) -> (f64, Align) {
        self.layout();
        let (start, size) = (self.starts[index], self.built[index]);
        let end = start + size;
        let align = match align {
            Align::Auto if end >= self.offset + self.height => Align::End,
            Align::Auto if start <= self.offset => Align::Start,
            Align::Auto => return (self.offset, Align::Auto),
            align => align,
        };
        if !self.attached {
            return (0.0, align);
        }
        let max = view.max_offset() + self.hold;
        let target = match align {
            Align::End if index == self.keys.len() - 1 => max,
            Align::End => end - self.height,
            Align::Center => start + (size - self.height) / 2.0,
            _ => start,
        };
        (target.min(max).max(0.0), align)
    }

    fn command_target(&mut self, command: Command, view: &dyn Viewport) -> f64 {
        match self.keys.len() {
            0 => command.last_target,
            count => self.offset_for(command.index.min(count - 1), command.align, view).0,
        }
    }

    pub fn scroll_to_index(&mut self, index: usize, align: ScrollAlign, at: f64, view: &dyn Viewport) {
        if self.keys.is_empty() {
            return;
        }
        let index = index.min(self.keys.len() - 1);
        let wanted = match align {
            ScrollAlign::Center => Align::Center,
            ScrollAlign::Auto => Align::Auto,
        };
        let (target, align) = self.offset_for(index, wanted, view);
        self.clamped = None;
        self.command = Some(Command { index, align, started_at: at, last_target: target, stable_frames: 0 });
        self.scroll(target, view);
        self.effects.frame = true;
    }

    pub fn reconcile(&mut self, at: f64, view: &dyn Viewport) {
        let Some(mut command) = self.command else { return };
        if at - command.started_at > MAX_RECONCILE_MS {
            self.command = None;
            return;
        }
        let target = self.command_target(command, view);
        if target == command.last_target && approx_equal(target, self.offset) {
            command.stable_frames += 1;
            if command.stable_frames >= STABLE_FRAMES {
                if self.offset != target {
                    self.scroll(target, view);
                }
                self.command = None;
                return;
            }
        } else {
            command.stable_frames = 0;
            if target != command.last_target {
                command.last_target = target;
                self.command = Some(command);
                self.scroll(target, view);
            }
        }
        self.command = Some(command);
        self.effects.frame = true;
    }
}
