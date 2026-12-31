use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::web::WebEventExt;
use ui_base::prelude::*;
use ui_kit::{Effects, Placed, ScrollAlign, Viewport, Virtualizer};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{
    HtmlElement, ResizeObserver, ResizeObserverBoxOptions, ResizeObserverEntry, ResizeObserverOptions, ResizeObserverSize, ScrollBehavior, ScrollToOptions,
};

const OVERSCAN: usize = 12;
const SCROLL_REST_MS: u32 = 150;
const MAX_TRAVEL_MS: f64 = 5000.0;
const STABLE_FRAMES: u32 = 2;

struct Rows {
    node: HtmlElement,
    held: bool,
}

impl Viewport for Rows {
    fn max_offset(&self) -> f64 {
        f64::from(self.node.scroll_height() - self.node.client_height())
    }

    fn scroll_to(&self, offset: f64) {
        if !self.held {
            self.node.set_scroll_y(offset);
        }
    }
}

struct Aim {
    max: f64,
    offset: Cell<f64>,
}

impl Viewport for Aim {
    fn max_offset(&self) -> f64 {
        self.max
    }

    fn scroll_to(&self, offset: f64) {
        self.offset.set(offset);
    }
}

fn aim(core: &mut Virtualizer, rows: &Rows, index: usize) -> f64 {
    let view = Aim { max: rows.max_offset(), offset: Cell::new(core.offset()) };
    core.scroll_to_index(index, ScrollAlign::Center, now(), &view);
    view.offset.get()
}

fn now() -> f64 {
    jskit::time::now_ms() as f64
}

fn arrived(target: f64, offset: f64) -> bool {
    (target - offset).abs() < 1.01
}

#[derive(Clone, Copy)]
struct Travel {
    index: usize,
    started_at: f64,
    target: f64,
    reported: f64,
    landed: bool,
    stable_frames: u32,
}

struct RowObserver {
    observer: ResizeObserver,
    delivering: Rc<Cell<bool>>,
    waiting: Rc<RefCell<Vec<HtmlElement>>>,
    _closure: Closure<dyn Fn(js_sys::Array, ResizeObserver)>,
}

impl RowObserver {
    fn new(machine: Machine) -> Option<Self> {
        let scope = ScopeHandle::current();
        let (delivering, waiting) = (Rc::new(Cell::new(false)), Rc::new(RefCell::new(Vec::new())));
        let (busy, rows) = (delivering.clone(), waiting.clone());
        let closure = Closure::<dyn Fn(js_sys::Array, ResizeObserver)>::new(move |entries: js_sys::Array, observer: ResizeObserver| {
            let measured = entries.iter().map(|entry| measured_entry(&entry.unchecked_into())).collect();
            scope.run(|| {
                if !busy.replace(true) {
                    let (busy, rows, observer) = (busy.clone(), rows.clone(), observer.clone());
                    frame(move || {
                        busy.set(false);
                        rows.take().iter().filter(|row: &&HtmlElement| row.is_connected()).for_each(|row| observe_row(&observer, row));
                    });
                }
                machine.measure(measured, &observer);
            });
        });
        let observer = ResizeObserver::new(closure.as_ref().unchecked_ref()).ok()?;
        Some(RowObserver { observer, delivering, waiting, _closure: closure })
    }

    fn observe(&self, row: &HtmlElement) {
        if self.delivering.get() {
            self.waiting.borrow_mut().push(row.clone());
        } else {
            observe_row(&self.observer, row);
        }
    }

    fn delivered(&self) {
        self.delivering.set(false);
    }
}

impl Drop for RowObserver {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

fn observe_row(observer: &ResizeObserver, row: &HtmlElement) {
    let options = ResizeObserverOptions::new();
    options.set_box(ResizeObserverBoxOptions::BorderBox);
    observer.observe_with_options(row, &options);
}

fn measured_entry(entry: &ResizeObserverEntry) -> (HtmlElement, f64) {
    let row: HtmlElement = entry.target().unchecked_into();
    let boxed = entry.border_box_size().get(0);
    let size = if boxed.is_undefined() { f64::from(row.offset_height()) } else { boxed.unchecked_into::<ResizeObserverSize>().block_size().round() };
    (row, size)
}

fn row_index(row: &HtmlElement) -> Option<usize> {
    row.get_attribute("data-index")?.parse().ok()
}

#[derive(Clone)]
struct Machine {
    core: Rc<RefCell<Virtualizer>>,
    travel: Rc<Cell<Option<Travel>>>,
    travelling: Rc<Cell<bool>>,
    reach: Rc<Cell<usize>>,
    framed: Rc<Cell<bool>>,
    scroller: ElementRef,
    redraw: Callback<()>,
}

impl Machine {
    fn with(&self, change: impl FnOnce(&mut Virtualizer, &Rows)) {
        let Some(node) = self.scroller.get() else { return };
        let travel = self.travel.get();
        let rows = Rows { node, held: travel.is_some() };
        let effects = {
            let mut core = self.core.borrow_mut();
            change(&mut core, &rows);
            if let Some(travel) = travel {
                aim(&mut core, &rows, travel.index);
            }
            core.take_effects()
        };
        self.settle(effects);
    }

    fn settle(&self, effects: Effects) {
        if effects.render {
            self.redraw.call(());
        }
        if effects.frame && self.travel.get().is_none() && !self.framed.replace(true) {
            let machine = self.clone();
            frame(move || {
                machine.framed.set(false);
                if machine.travel.get().is_none() {
                    machine.with(|core, rows| core.reconcile(now(), rows));
                }
            });
        }
    }

    fn measures(&self, index: usize) -> bool {
        self.travel.get().is_none_or(|travel| index.abs_diff(travel.index) <= self.reach.get())
    }

    fn measure(&self, measured: Vec<(HtmlElement, f64)>, observer: &ResizeObserver) {
        self.with(|core, rows| {
            core.resized(f64::from(rows.node.client_height()));
            core.begin_batch();
            for (row, size) in measured {
                if !row.is_connected() {
                    observer.unobserve(&row);
                    continue;
                }
                if let Some(index) = row_index(&row).filter(|index| self.measures(*index)) {
                    core.resize_row(index, size, rows);
                }
            }
            core.end_batch(rows);
        });
    }

    fn mounted(&self, event: &MountedEvent, observer: Option<&RowObserver>) {
        let Some(row) = event.data().try_as_web_event().and_then(|element| element.dyn_into::<HtmlElement>().ok()) else { return };
        if let Some(observer) = observer {
            observer.observe(&row);
        }
        let Some(index) = row_index(&row).filter(|index| row.is_connected() && self.measures(*index)) else { return };
        self.with(|core, rows| {
            if (rows.held || core.measures_on_mount()) && !core.is_measured(index) {
                core.resize_row(index, f64::from(row.offset_height()), rows);
            }
        });
    }

    fn scrolled(&self, node: &HtmlElement, scrolling: bool) {
        let offset = node.scroll_y();
        if let Some(travel) = self.travel.get().filter(|travel| travel.landed && !arrived(travel.target, offset)) {
            let target = aim(&mut self.core.borrow_mut(), &Rows { node: node.clone(), held: true }, travel.index);
            if !arrived(target, offset) {
                self.travel.set(None);
            }
        }
        self.travel.set(self.travel.get().map(|travel| Travel { reported: offset, ..travel }));
        self.with(|core, rows| core.scrolled(offset, scrolling, rows));
    }

    fn jump(&self, index: usize) {
        self.travel.set(None);
        self.with(|core, rows| core.scroll_to_index(index, ScrollAlign::Center, now(), rows));
    }

    fn land(&self, index: usize) {
        self.travel.set(None);
        self.with(|core, rows| {
            core.scroll_to_index(index, ScrollAlign::Center, now(), rows);
            (0..STABLE_FRAMES).for_each(|_| core.reconcile(now(), rows));
        });
    }

    fn glide(&self, index: usize) {
        let Some(node) = self.scroller.get() else { return };
        let index = index.min(self.core.borrow().count().saturating_sub(1));
        let reported = self.travel.get().map_or_else(|| self.core.borrow().offset(), |travel| travel.reported);
        let target = aim(&mut self.core.borrow_mut(), &Rows { node: node.clone(), held: true }, index);
        self.travel.set(Some(Travel { index, started_at: now(), target, reported, landed: arrived(target, reported), stable_frames: 0 }));
        glide_to(&node, target);
        self.follow();
    }

    fn follow(&self) {
        if self.travelling.replace(true) {
            return;
        }
        let machine = self.clone();
        frame(move || {
            machine.travelling.set(false);
            machine.step();
        });
    }

    fn step(&self) {
        let Some(travel) = self.travel.get() else { return };
        let Some(node) = self.scroller.get() else { return };
        if now() - travel.started_at > MAX_TRAVEL_MS {
            self.travel.set(None);
            self.scrolled(&node, false);
            return;
        }
        let target = aim(&mut self.core.borrow_mut(), &Rows { node: node.clone(), held: true }, travel.index);
        if target == travel.target {
            let arrived = arrived(target, travel.reported);
            let stable_frames = if arrived { travel.stable_frames + 1 } else { 0 };
            if stable_frames >= STABLE_FRAMES {
                self.land(travel.index);
                return;
            }
            self.travel.set(Some(Travel { landed: travel.landed || arrived, stable_frames, ..travel }));
        } else {
            let height = match node.client_height() {
                0 => 600.0,
                height => f64::from(height),
            };
            if (target - travel.reported).abs() <= height {
                self.jump(travel.index);
                return;
            }
            self.travel.set(Some(Travel { target, landed: false, stable_frames: 0, ..travel }));
            glide_to(&node, target);
        }
        self.follow();
    }
}

fn glide_to(node: &HtmlElement, top: f64) {
    let options = ScrollToOptions::new();
    options.set_top(top);
    options.set_behavior(ScrollBehavior::Smooth);
    node.scroll_to_with_scroll_to_options(&options);
}

#[derive(Clone)]
pub struct RowControl {
    machine: Machine,
    observer: Rc<Option<RowObserver>>,
}

impl RowControl {
    pub fn mounted(&self, event: &MountedEvent) {
        self.machine.mounted(event, (*self.observer).as_ref());
    }

    pub fn scroll_to(&self, index: usize, smooth: bool) {
        if smooth {
            self.machine.glide(index);
        } else {
            self.machine.jump(index);
        }
    }
}

pub struct TranscriptRows {
    pub total: f64,
    pub placed: Vec<Placed>,
    pub control: RowControl,
}

pub fn use_transcript_rows<T: 'static>(scroller: ElementRef, lines: &Rc<Vec<T>>, key: fn(&T) -> String, estimate: fn(&[T], usize) -> f64) -> TranscriptRows {
    let update = use_hook(dioxus::core::schedule_update);
    let redraw = use_callback(move |()| update());
    let machine = use_hook(|| Machine {
        core: Rc::new(RefCell::new(Virtualizer::new())),
        travel: Rc::default(),
        travelling: Rc::default(),
        reach: Rc::new(Cell::new(OVERSCAN)),
        framed: Rc::default(),
        scroller,
        redraw,
    });
    let observer = use_hook(|| Rc::new(RowObserver::new(machine.clone())));
    let rest = use_timer();
    let known = use_hook(|| Rc::new(RefCell::new(None::<Rc<Vec<T>>>)));
    if !known.borrow().as_ref().is_some_and(|known| Rc::ptr_eq(known, lines)) {
        let keys = lines.iter().map(key).collect();
        let estimates = (0..lines.len()).map(|index| estimate(lines, index)).collect();
        machine.core.borrow_mut().set_rows(keys, estimates, OVERSCAN);
        *known.borrow_mut() = Some(lines.clone());
    }
    let (total, placed) = {
        let mut core = machine.core.borrow_mut();
        (core.total(), core.placed())
    };
    if let Some(node) = scroller.get() {
        let (top, bottom) = (node.scroll_y(), node.scroll_y() + f64::from(node.client_height()));
        let seen = placed.iter().filter(|row| row.start + row.size > top && row.start < bottom).count();
        machine.reach.set(OVERSCAN.max(seen.saturating_sub(1).div_ceil(2)));
    }

    let scrolled = machine.clone();
    let delivered = observer.clone();
    use_listener_with(Target::Element(scroller), "scroll", ListenerOptions { capture: false, passive: Some(true) }, move |_| {
        let Some(node) = scroller.get() else { return };
        if let Some(observer) = &*delivered {
            observer.delivered();
        }
        let resting = scrolled.clone();
        rest.set(SCROLL_REST_MS, move || {
            if let Some(node) = resting.scroller.get() {
                resting.scrolled(&node, false);
            }
        });
        scrolled.scrolled(&node, true);
    });
    let sized = machine.clone();
    use_resize(scroller, move |_, height| sized.with(|core, _| core.resized(height)));
    let attaching = machine.clone();
    use_mount(move || {
        attaching.with(|core, rows| {
            core.resized(f64::from(rows.node.client_height()));
            core.attach(rows);
        });
    });
    let committing = machine.clone();
    use_after_every_render(move || committing.with(|core, rows| core.committed(rows)));
    TranscriptRows { total, placed, control: RowControl { machine, observer } }
}
