use std::cell::Cell;
use std::collections::HashMap;

use serde::Deserialize;
use ui_kit::virtual_list::{ScrollAlign, Viewport, Virtualizer};

const FRAME_MS: f64 = 16.0;
const REST_MS: f64 = 150.0;
const SLACK: f64 = 48.0;

type Row = (i64, f64, f64);

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
enum Argument {
    Word(String),
    Number(f64),
    Rows(Vec<Row>),
}

#[derive(Deserialize)]
struct Scenario {
    height: f64,
    overscan: usize,
    stick: bool,
    rows: Vec<Row>,
    ops: Vec<Vec<Argument>>,
    trace: Vec<[f64; 6]>,
}

struct Seat {
    id: i64,
    index: usize,
    start: f64,
    seen: Option<f64>,
    observed: bool,
}

#[derive(Default)]
struct Dom {
    real: HashMap<i64, f64>,
    height: Cell<f64>,
    total: f64,
    seats: Vec<Seat>,
    top: Cell<f64>,
    over: Cell<bool>,
}

impl Dom {
    fn scroll_height(&self) -> f64 {
        let end = self.seats.iter().map(|seat| seat.start + self.real[&seat.id]).fold(self.total, f64::max);
        end.max(self.height.get())
    }

    fn set_top(&self, at: f64) {
        self.over.set(false);
        self.top.set(at.max(0.0).min(self.max_offset()));
    }

    fn clamp(&self) {
        if !self.over.get() {
            self.top.set(self.top.get().min(self.max_offset()));
        }
    }
}

impl Viewport for Dom {
    fn max_offset(&self) -> f64 {
        self.scroll_height() - self.height.get()
    }

    fn scroll_to(&self, offset: f64) {
        self.set_top(offset);
    }
}

struct Page {
    core: Virtualizer,
    dom: Dom,
    rows: Vec<Row>,
    overscan: usize,
    stick: bool,
    changed: bool,
    mounted: bool,
    dirty: bool,
    framed: bool,
    delivering: bool,
    now: f64,
    rest: Option<f64>,
    dispatched: f64,
    pinned: bool,
    stuck: Option<(f64, usize)>,
    viewport: f64,
}

impl Page {
    fn new(plan: &Scenario) -> Self {
        let dom = Dom { real: plan.rows.iter().map(|row| (row.0, row.2)).collect(), height: Cell::new(plan.height), ..Dom::default() };
        let mut page = Page {
            core: Virtualizer::new(),
            dom,
            rows: plan.rows.clone(),
            overscan: plan.overscan,
            stick: plan.stick,
            changed: true,
            mounted: false,
            dirty: true,
            framed: false,
            delivering: false,
            now: 0.0,
            rest: None,
            dispatched: 0.0,
            pinned: true,
            stuck: None,
            viewport: plan.height,
        };
        page.flush();
        page
    }

    fn with(&mut self, change: impl FnOnce(&mut Virtualizer, &Dom)) {
        change(&mut self.core, &self.dom);
        let effects = self.core.take_effects();
        self.dirty |= effects.render;
        self.framed |= effects.frame;
    }

    fn flush(&mut self) {
        let mut rounds = 0;
        while std::mem::take(&mut self.dirty) {
            rounds += 1;
            assert!(rounds < 50, "멈추지 않는 그리기");
            self.render();
        }
    }

    fn render(&mut self) {
        if std::mem::take(&mut self.changed) {
            let keys = self.rows.iter().map(|row| row.0.to_string()).collect();
            let estimates = self.rows.iter().map(|row| row.1).collect();
            self.core.set_rows(keys, estimates, self.overscan);
        }
        self.dom.total = self.core.total();
        let placed = self.core.placed();
        let mut before: HashMap<i64, Seat> = self.dom.seats.drain(..).map(|seat| (seat.id, seat)).collect();
        let mut fresh = Vec::new();
        for row in placed {
            let id = self.rows[row.index].0;
            let seat = before.remove(&id).unwrap_or_else(|| {
                fresh.push(row.index);
                Seat { id, index: 0, start: 0.0, seen: None, observed: false }
            });
            self.dom.seats.push(Seat { index: row.index, start: row.start, ..seat });
        }
        self.dom.clamp();
        for index in fresh {
            let id = self.rows[index].0;
            let height = self.dom.real[&id];
            if !self.delivering {
                self.observe();
            }
            self.with(|core, dom| {
                if core.measures_on_mount() && !core.is_measured(index) {
                    core.resize_row(index, height, dom);
                }
            });
        }
        if !std::mem::replace(&mut self.mounted, true) {
            self.with(|core, dom| {
                core.resized(dom.height.get());
                core.attach(dom);
            });
        }
        self.with(|core, dom| core.committed(dom));
        let stuck = Some((self.dom.total, self.rows.len()));
        if self.stick && self.pinned && stuck != self.stuck {
            self.dom.set_top(self.dom.scroll_height());
        }
        self.stuck = stuck;
    }

    fn observe(&mut self) {
        for seat in &mut self.dom.seats {
            seat.observed = true;
        }
    }

    fn frame(&mut self) {
        self.now += FRAME_MS;
        if self.rest.is_some_and(|at| at <= self.now) {
            self.rest = None;
            self.with(|core, dom| core.scrolled(dom.top.get(), false, dom));
            self.flush();
        }
        if self.dom.top.get() != self.dispatched {
            self.dispatched = self.dom.top.get();
            self.pinned = self.dom.scroll_height() - self.dom.top.get() - self.dom.height.get() <= SLACK;
            self.rest = Some(self.now + REST_MS);
            self.with(|core, dom| core.scrolled(dom.top.get(), true, dom));
            self.flush();
        }
        self.delivering = false;
        self.observe();
        if std::mem::take(&mut self.framed) {
            let now = self.now;
            self.with(|core, dom| core.reconcile(now, dom));
            self.flush();
        }
        let mut measured = Vec::new();
        for seat in &mut self.dom.seats {
            let height = self.dom.real[&seat.id];
            if seat.observed && seat.seen != Some(height) {
                seat.seen = Some(height);
                measured.push((seat.id, height));
            }
        }
        if self.viewport != self.dom.height.get() {
            self.viewport = self.dom.height.get();
            self.with(|core, dom| core.resized(dom.height.get()));
            self.flush();
        }
        if !measured.is_empty() {
            self.delivering = true;
            self.with(|core, dom| {
                core.begin_batch();
                for (id, height) in measured {
                    if let Some(seat) = dom.seats.iter().find(|seat| seat.id == id) {
                        core.resize_row(seat.index, height, dom);
                    }
                }
                core.end_batch(dom);
            });
            self.flush();
        }
    }

    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.frame();
        }
    }

    fn redraw(&mut self) {
        self.dom.real.extend(self.rows.iter().map(|row| (row.0, row.2)).filter(|(id, _)| !self.dom.real.contains_key(id)).collect::<Vec<_>>());
        self.changed = true;
        self.dirty = true;
        self.flush();
    }

    fn apply(&mut self, op: &[Argument]) {
        let number = |at: usize| match &op[at] {
            Argument::Number(number) => *number,
            other => panic!("수가 아니다: {other:?}"),
        };
        let rows = |at: usize| match &op[at] {
            Argument::Rows(rows) => rows.clone(),
            other => panic!("줄이 아니다: {other:?}"),
        };
        let Argument::Word(name) = &op[0] else { panic!("이름이 없다: {op:?}") };
        match name.as_str() {
            "wheel" => self.dom.set_top(self.dom.top.get() + number(1)),
            "over" => {
                self.dom.over.set(true);
                self.dom.top.set(if number(1) < 0.0 { number(1) } else { self.dom.max_offset() + number(1) });
                self.frames(3);
                if self.dom.over.get() {
                    self.dom.set_top(self.dom.top.get());
                }
            }
            "grow" => {
                let id = number(1) as i64;
                if self.rows.iter().any(|row| row.0 == id) {
                    self.dom.real.insert(id, number(2));
                }
                self.dom.clamp();
            }
            "append" => {
                self.rows.extend(rows(1));
                self.redraw();
            }
            "prepend" => {
                self.rows.splice(0..0, rows(1));
                self.redraw();
            }
            "drop" => {
                let from = number(1) as usize;
                self.rows.drain(from..from + number(2) as usize);
                self.redraw();
            }
            "height" => {
                self.dom.height.set(number(1));
                self.dom.clamp();
            }
            "seek" => {
                self.pinned = false;
                let Argument::Word(align) = &op[2] else { panic!("자리가 없다: {op:?}") };
                let align = if align == "auto" { ScrollAlign::Auto } else { ScrollAlign::Center };
                let (index, now) = (number(1) as usize, self.now);
                self.with(|core, dom| core.scroll_to_index(index, align, now, dom));
                self.flush();
            }
            other => panic!("모르는 일: {other}"),
        }
        self.frames(number(op.len() - 1) as usize);
    }

    fn state(&self) -> [f64; 6] {
        let edge = |seat: Option<&Seat>| seat.map_or((-1.0, 0.0), |seat| (seat.index as f64, seat.start));
        let (first, last) = (edge(self.dom.seats.first()), edge(self.dom.seats.last()));
        [self.dom.top.get(), self.dom.total, first.0, last.0, first.1, last.1]
    }
}

#[test]
fn 스크롤과_줄_높이가_어떻게_바뀌어도_원래_라이브러리와_같은_자리에_놓는다() {
    let scenarios: Vec<Scenario> = serde_json::from_str(include_str!("golden/virtual.json")).unwrap();
    assert!(scenarios.len() >= 90);
    let mut wrong = Vec::new();
    let mut unlike = 0;
    for (at, plan) in scenarios.iter().enumerate() {
        let mut page = Page::new(plan);
        page.frames(2);
        let mut states = vec![page.state()];
        for op in &plan.ops {
            page.apply(op);
            states.push(page.state());
        }
        page.frames(30);
        states.push(page.state());
        let Some(step) = (0..states.len()).find(|step| states[*step] != plan.trace[*step]) else { continue };
        unlike += 1;
        let op = step.checked_sub(1).and_then(|step| plan.ops.get(step));
        wrong.push(format!("{at}#{step} {op:?}\n  원래 {:?}\n  여기 {:?}\n  끝 {:?} / {:?}", plan.trace[step], states[step], plan.trace.last(), states.last()));
    }
    assert!(wrong.is_empty(), "{unlike}/{}\n{}", scenarios.len(), wrong.into_iter().take(12).collect::<Vec<_>>().join("\n"));
}

struct Still(f64, Cell<f64>);

impl Viewport for Still {
    fn max_offset(&self) -> f64 {
        self.0
    }

    fn scroll_to(&self, offset: f64) {
        self.1.set(offset);
    }
}

fn keys(count: usize) -> Vec<String> {
    (0..count).map(|index| format!("k{index}")).collect()
}

#[test]
fn 위_여백과_처음_자리와_잰_높이를_받아_그_자리에서_시작한다() {
    let mut list = Virtualizer::starting(24.0, 1000.0, [("k0".to_owned(), 300.0)]);
    list.set_rows(keys(100), vec![100.0; 100], 0);
    assert_eq!(list.total(), 300.0 + 9900.0);
    let view = Still(10_200.0 + 48.0 - 500.0, Cell::new(0.0));
    list.resized(500.0);
    list.attach(&view);
    assert_eq!(view.1.get(), 1000.0);
    let placed = list.placed();
    assert_eq!((placed[0].index, placed[0].start), (7, 24.0 + 300.0 + 600.0));
    assert_eq!(placed.last().unwrap().index, 12);
    assert_eq!(list.row_at(1000.0), Some(("k7", 924.0)));
    assert_eq!(list.row_at(0.0), Some(("k0", 24.0)));
    assert_eq!(list.measured().collect::<Vec<_>>(), [("k0", 300.0)]);
}

#[test]
fn 붙들어_둔_줄은_보이는_자리_밖에서도_차례대로_그린다() {
    let mut list = Virtualizer::starting(0.0, 1000.0, []);
    list.set_rows(keys(100), vec![100.0; 100], 0);
    list.keep(vec![2, 12, 98, 100]);
    list.resized(300.0);
    list.attach(&Still(9700.0, Cell::new(0.0)));
    assert_eq!(list.placed().iter().map(|row| row.index).collect::<Vec<_>>(), [2, 10, 11, 12, 98]);
}

#[test]
fn 뒤쪽만_갈아_끼우면_앞의_자리는_그대로다() {
    let mut list = Virtualizer::new();
    list.set_rows(keys(10), vec![10.0; 10], 0);
    let view = Still(0.0, Cell::new(0.0));
    list.resized(500.0);
    list.attach(&view);
    list.placed();
    list.resize_row(3, 40.0, &view);
    list.splice_rows(8, ["x".to_owned(), "y".to_owned(), "z".to_owned()], [5.0, 6.0, 7.0], 0);
    assert_eq!(list.count(), 11);
    assert_eq!(list.total(), 110.0 + 18.0);
    let placed = list.placed();
    assert_eq!((placed[8].start, placed[9].start, placed[10].start), (110.0, 115.0, 121.0));
}

#[test]
fn 자리가_같은_줄이_여럿이면_원래_라이브러리와_같은_줄에서_시작한다() {
    let folded: Vec<f64> = (0..60).map(|index| if index < 25 { 0.0 } else { 40.0 }).collect();
    let cases: [(Vec<f64>, &[(f64, usize)]); 4] = [
        (folded, &[(-1.0, 0), (0.0, 14), (0.5, 25), (40.0, 26), (41.0, 26), (1360.0, 59), (5000.0, 59)]),
        (vec![10.0, 0.0, 0.0, 0.0, 10.0, 0.0, 10.0], &[(-3.0, 0), (0.0, 0), (5.0, 0), (10.0, 3), (15.0, 4), (20.0, 5), (30.0, 6), (31.0, 6)]),
        (vec![0.0, 0.0], &[(0.0, 0), (1.0, 1)]),
        (vec![5.0], &[(0.0, 0), (9.0, 0)]),
    ];
    for (sizes, expected) in cases {
        let mut list = Virtualizer::new();
        list.set_rows(keys(sizes.len()), sizes, 0);
        for (offset, index) in expected {
            assert_eq!(list.row_at(*offset).map(|(key, _)| key.to_owned()), Some(format!("k{index}")), "{offset}");
        }
    }
}
