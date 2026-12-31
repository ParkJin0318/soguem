use std::collections::VecDeque;
use std::ops::Range;

const ABOVE: f64 = 600.0;
const BELOW: f64 = 300.0;
const BOTTOM_SLACK: f64 = 48.0;
const SAME_HEIGHT: f64 = 1.01;
const OPENING_RETRY_MS: u32 = 300;
const RETRY_MS: u32 = 150;
const SMOOTH_LIMIT_MS: u32 = 1_200;
const GLIDE_MS: u32 = 1_000;
const DIRECTION_MS: u32 = 50;
const BOTTOM_MS: u32 = 50;
const SCROLLING_MS: u32 = 100;
const GROWTH_MS: u32 = 100;
const NUDGE_MS: u32 = 200;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    pub rows: Range<usize>,
    pub before: f64,
    pub after: f64,
    pub shift: f64,
    pub hidden: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub top: f64,
    pub viewport: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    Direction,
    Bottom,
    Scrolling,
    Growth,
    Nudge,
    Seek,
    Glide,
}

impl Wait {
    pub const COUNT: usize = 7;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Order {
    ScrollTo { top: f64, smooth: bool },
    ScrollBy(f64),
    Wait(Wait, u32),
    AtBottom(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heading {
    Still,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Goal {
    LastStart,
    End { smooth: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seek {
    goal: Goal,
    refreshed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Jumps<T> {
    count: u32,
    amount: T,
}

#[derive(Debug)]
pub struct ListCore {
    keeps_momentum: bool,
    count: Option<usize>,
    guess: Option<f64>,
    sizes: Vec<Option<f64>>,
    offsets: Vec<f64>,
    header: f64,
    footer: f64,
    viewport: f64,
    place: Option<Place>,
    left: Option<Place>,
    judged: Place,
    span: (f64, f64),
    rows: Range<usize>,
    listed: (usize, f64),
    opening: Option<f64>,
    shift: f64,
    late: f64,
    jump: Jumps<f64>,
    jumps_used: u32,
    turned: Heading,
    heading: Heading,
    calming: bool,
    nudged: bool,
    scrolling: bool,
    at_bottom: Option<bool>,
    shown_bottom: bool,
    showing_bottom: bool,
    shrunk: bool,
    watching: bool,
    follows: bool,
    seek: Option<Seek>,
    gliding_to: Option<f64>,
    orders: VecDeque<Order>,
}

impl ListCore {
    pub fn new(keeps_momentum: bool) -> Self {
        ListCore {
            keeps_momentum,
            count: None,
            guess: None,
            sizes: Vec::new(),
            offsets: vec![0.0],
            header: 0.0,
            footer: 0.0,
            viewport: 0.0,
            place: None,
            left: None,
            judged: Place::default(),
            span: (0.0, 0.0),
            rows: 0..0,
            listed: (0, 0.0),
            opening: None,
            shift: 0.0,
            late: 0.0,
            jump: Jumps::default(),
            jumps_used: 0,
            turned: Heading::Down,
            heading: Heading::Down,
            calming: false,
            nudged: false,
            scrolling: false,
            at_bottom: None,
            shown_bottom: true,
            showing_bottom: false,
            shrunk: false,
            watching: false,
            follows: false,
            seek: None,
            gliding_to: None,
            orders: VecDeque::new(),
        }
    }

    pub fn total(&self) -> f64 {
        self.offsets.last().copied().unwrap_or_default()
    }

    pub fn offset(&self, index: usize) -> f64 {
        self.offsets[index.min(self.offsets.len() - 1)]
    }

    pub fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    pub fn keeps_bottom(&self) -> bool {
        self.shown_bottom && self.opening.is_none()
    }

    pub fn next_order(&mut self) -> Option<Order> {
        self.orders.pop_front()
    }

    pub fn drawn(&self) -> Drawn {
        let (before, after) = (self.offset(self.rows.start), self.total() - self.offset(self.rows.end));
        Drawn { rows: self.rows.clone(), before, after, shift: self.shift, hidden: self.is_opening() }
    }

    pub fn set_count(&mut self, count: usize, by_owner: bool) {
        let before = self.count.replace(count);
        if before != Some(count) {
            self.sizes.truncate(count);
            self.sizes.resize(count, None);
            self.lay_out();
        }
        match before {
            None => self.opening = (count > 1).then_some(0.0),
            Some(before) if before != count => {
                self.relist();
                if self.opening.is_none() && (self.at_bottom == Some(true) || self.seek.is_some()) {
                    self.follows = true;
                }
            }
            Some(_) if by_owner => self.watch_growth(),
            Some(_) => {}
        }
        if by_owner && self.shrunk {
            self.go(Goal::End { smooth: false });
        }
    }

    pub fn resized(&mut self, header: f64, footer: f64, viewport: f64) {
        let resized = self.viewport != viewport;
        self.header = header;
        self.footer = footer;
        self.viewport = viewport;
        if self.opening.is_some() {
            return;
        }
        let late = std::mem::take(&mut self.late);
        if late != 0.0 {
            self.nudge(late);
        }
        self.look();
        if resized {
            self.judge_bottom();
        }
    }

    pub fn measured(&mut self, place: Place, sizes: &[(usize, f64)]) -> bool {
        if self.opening.is_some() {
            self.open(sizes);
            return false;
        }
        self.placed(place);
        let changed = self.learn(sizes);
        if changed {
            self.relist();
        }
        self.refreshed(changed);
        changed
    }

    pub fn scrolled(&mut self, place: Place) {
        self.placed(place);
        let reached = |goal: f64| (place.top - goal).abs() < 1.0 || place.top <= 0.0 || place.top == place.height - place.viewport;
        if self.gliding_to.is_some_and(reached) {
            self.gliding_to = None;
            self.reached();
        }
    }

    pub fn aim(&mut self, place: Place, top: f64, smooth: bool) -> Option<f64> {
        let goal = top.min(place.height - place.viewport).max(0.0).ceil();
        if (place.height - place.viewport).abs() < SAME_HEIGHT || goal == place.top {
            self.placed(place);
            if smooth {
                self.reached();
            }
            return None;
        }
        self.gliding_to = smooth.then_some(goal);
        if smooth {
            self.wait(Wait::Glide, GLIDE_MS);
        }
        Some(goal)
    }

    pub fn to_bottom(&mut self, smooth: bool) {
        self.orders.push_back(Order::ScrollTo { top: f64::MAX, smooth });
    }

    pub fn due(&mut self, wait: Wait) {
        match wait {
            Wait::Direction => {
                self.calming = false;
                self.heading = Heading::Still;
            }
            Wait::Bottom => {
                self.showing_bottom = false;
                let at_bottom = self.at_bottom == Some(true);
                if std::mem::replace(&mut self.shown_bottom, at_bottom) != at_bottom {
                    self.orders.push_back(Order::AtBottom(at_bottom));
                    self.watch_growth();
                }
            }
            Wait::Scrolling => {
                self.scrolling = false;
                let shift = std::mem::take(&mut self.shift);
                if shift < 0.0 {
                    self.late = -shift;
                } else if shift > 0.0 {
                    self.nudge(-shift);
                    self.look();
                }
            }
            Wait::Growth => self.watching = false,
            Wait::Nudge => self.nudged = false,
            Wait::Seek => self.seek = None,
            Wait::Glide => {
                self.gliding_to = None;
                self.reached();
            }
        }
    }

    fn open(&mut self, sizes: &[(usize, f64)]) {
        if self.guess.is_none() {
            if self.learn(sizes) {
                self.aim_at_last();
            } else {
                self.span = (0.0, self.viewport);
                self.rows = 0..1;
            }
            return;
        }
        loop {
            let (rows, Some(top)) = (self.rows.clone(), self.opening) else { return };
            let real: Option<Vec<f64>> = rows.clone().map(|index| Some(sizes.iter().find(|(row, _)| *row == index)?.1)).collect();
            let Some(real) = real else { return };
            let drawn = self.drawn();
            let height = self.header + drawn.before + real.iter().sum::<f64>() + drawn.after + self.footer;
            let max = (height - self.viewport).round().max(0.0);
            if max < top {
                self.opening = Some(max);
                self.look();
            } else if self.learn(sizes) {
                self.relist();
                self.aim_at_last();
            } else {
                return self.opened(Place { top, viewport: self.viewport, height: max + self.viewport });
            }
            if self.rows != rows {
                return;
            }
        }
    }

    fn aim_at_last(&mut self) {
        let max = self.header + self.total() + self.footer - self.viewport;
        self.opening = Some(max.min(self.header + self.offset(self.last())).max(0.0).ceil());
        self.look();
    }

    fn opened(&mut self, place: Place) {
        self.opening = None;
        self.place = Some(place);
        self.heading = Heading::Still;
        self.go(Goal::LastStart);
        self.wait(Wait::Seek, OPENING_RETRY_MS);
    }

    fn wavers(&self, place: Place) -> bool {
        let at_end = |place: Place| place.height - place.viewport - place.top < 1.0;
        self.left == Some(place)
            && self.place.is_some_and(|now| at_end(now) && at_end(place) && now.height != place.height && (now.height - place.height).abs() < SAME_HEIGHT)
    }

    fn placed(&mut self, place: Place) {
        if self.wavers(place) {
            return;
        }
        let before = self.place.replace(place);
        if before != Some(place) {
            self.left = before;
        }
        let moved = before.is_none_or(|before| before.top != place.top);
        if moved && before.is_some() {
            self.scrolling = true;
            self.wait(Wait::Scrolling, SCROLLING_MS);
        }
        self.look();
        self.judge_bottom();
        let before = before.unwrap_or_default();
        if (before.height - place.height).abs() >= SAME_HEIGHT {
            let touches_end = place.height - (place.top + place.viewport) < 1.0;
            let amount = if touches_end { before.top - place.top } else { 0.0 };
            self.jump = Jumps { count: self.jump.count + 1, amount };
        }
        if moved {
            if !self.nudged {
                self.turned = if place.top < before.top { Heading::Up } else { Heading::Down };
            }
            self.heading = self.turned;
        }
        if !self.calming {
            self.calming = true;
            self.wait(Wait::Direction, DIRECTION_MS);
        }
    }

    fn judge_bottom(&mut self) {
        let Some(place) = self.place else { return };
        let near = place.top + self.viewport - place.height > -BOTTOM_SLACK;
        let before = std::mem::replace(&mut self.judged, Place { viewport: self.viewport, ..place });
        if self.at_bottom == Some(near) {
            return;
        }
        let grew = !near && place.height > before.height;
        self.at_bottom = Some(near);
        self.shrunk = !near && !grew && self.viewport < before.viewport;
        if !self.showing_bottom {
            self.showing_bottom = true;
            self.wait(Wait::Bottom, BOTTOM_MS);
        }
        let watched = std::mem::take(&mut self.watching) && grew && !self.follows;
        if watched || self.shrunk {
            self.go(Goal::End { smooth: false });
        }
    }

    fn watch_growth(&mut self) {
        if self.opening.is_none() {
            self.watching = true;
            self.wait(Wait::Growth, GROWTH_MS);
        }
    }

    fn refreshed(&mut self, changed: bool) {
        match &mut self.seek {
            Some(Seek { goal: Goal::End { smooth: true }, refreshed }) => *refreshed |= changed,
            Some(Seek { goal, .. }) if changed => {
                let goal = *goal;
                self.go(goal);
            }
            _ => {}
        }
        if std::mem::take(&mut self.follows) {
            self.go(Goal::End { smooth: true });
        }
    }

    fn reached(&mut self) {
        match self.seek {
            Some(Seek { goal: goal @ Goal::End { smooth: true }, refreshed: true }) => self.go(goal),
            Some(Seek { goal: Goal::End { smooth: true }, refreshed: false }) => self.seek = None,
            _ => {}
        }
    }

    fn go(&mut self, goal: Goal) {
        let last = self.last();
        let start = self.offset(last) + self.header;
        let (top, smooth) = match goal {
            Goal::LastStart => (start, false),
            Goal::End { smooth } => (self.offset(last + 1) + self.header - self.viewport + self.footer, smooth),
        };
        self.seek = Some(Seek { goal, refreshed: false });
        self.wait(Wait::Seek, if smooth { SMOOTH_LIMIT_MS } else { RETRY_MS });
        self.orders.push_back(Order::ScrollTo { top, smooth });
    }

    fn nudge(&mut self, amount: f64) {
        self.nudged = true;
        self.wait(Wait::Nudge, NUDGE_MS);
        self.orders.push_back(Order::ScrollBy(amount));
    }

    fn wait(&mut self, wait: Wait, ms: u32) {
        self.orders.push_back(Order::Wait(wait, ms));
    }

    fn last(&self) -> usize {
        self.count.unwrap_or_default().saturating_sub(1)
    }

    fn top(&self) -> Option<f64> {
        self.opening.or(self.place.map(|place| place.top))
    }

    fn look(&mut self) {
        if self.widen() {
            self.relist();
        }
    }

    fn relist(&mut self) {
        loop {
            let rows = self.rows_in_span();
            let before = std::mem::replace(&mut self.rows, rows);
            let listed = (self.count.unwrap_or_default(), self.total());
            let (count, total) = std::mem::replace(&mut self.listed, listed);
            let at_start = before.start == 0 && self.rows.start == 0;
            if count == listed.0 && !before.is_empty() && !self.rows.is_empty() && !at_start {
                self.compensate(listed.1 - total);
            }
            if !self.widen() {
                return;
            }
        }
    }

    fn compensate(&mut self, grown: f64) {
        let mut amount = grown;
        if grown != 0.0 && self.jumps_used != self.jump.count {
            self.jumps_used = self.jump.count;
            amount += self.jump.amount;
        }
        let away = self.top().is_some_and(|top| top != 0.0);
        if amount == 0.0 || self.opening.is_some() || self.seek.is_some() || !away || self.heading != Heading::Up {
            return;
        }
        if self.keeps_momentum && self.scrolling {
            self.shift -= amount;
        } else {
            self.shift = 0.0;
            self.nudge(amount);
        }
    }

    fn widen(&mut self) -> bool {
        let Some(top) = self.top().filter(|_| self.viewport > 0.0) else { return false };
        let (first, end) = (self.offset(self.rows.start), self.offset(self.rows.end));
        let content = top - self.shift;
        let above = (self.header - content).max(0.0);
        let up = first - self.shift + self.header > top - ABOVE;
        let down = end - self.shift + self.header < top - above + self.viewport + BELOW;
        let span = ((content - self.header - ABOVE).max(0.0), content - above + self.viewport + BELOW);
        (up || down) && std::mem::replace(&mut self.span, span) != span
    }

    fn rows_in_span(&self) -> Range<usize> {
        let count = self.count.unwrap_or_default();
        if self.span == (0.0, 0.0) || count == 0 {
            return 0..0;
        }
        if self.guess.is_none() {
            return 0..1;
        }
        let start = self.offsets[1..].partition_point(|end| *end <= self.span.0);
        start..self.offsets[..count].partition_point(|offset| *offset < self.span.1).max(start)
    }

    fn learn(&mut self, sizes: &[(usize, f64)]) -> bool {
        let Some(guess) = self.guess else {
            self.guess = sizes.first().map(|(_, size)| size.round());
            self.lay_out();
            return self.guess.is_some();
        };
        let mut changed = false;
        for (index, size) in sizes {
            let size = size.round();
            if let Some(known) = self.sizes.get_mut(*index)
                && known.unwrap_or(guess) != size
            {
                *known = Some(size);
                changed = true;
            }
        }
        if changed {
            self.lay_out();
        }
        changed
    }

    fn lay_out(&mut self) {
        let guess = self.guess.unwrap_or_default();
        let mut end = 0.0;
        self.offsets.clear();
        self.offsets.push(end);
        for size in &self.sizes {
            end += size.unwrap_or(guess);
            self.offsets.push(end);
        }
    }
}
