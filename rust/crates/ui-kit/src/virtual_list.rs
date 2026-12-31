mod virtualizer;

use std::cell::{Cell, RefCell};
use std::ops::Deref;
use std::rc::Rc;

use dioxus::web::WebEventExt;
use ui_base::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{HtmlElement, ResizeObserver, ResizeObserverBoxOptions, ResizeObserverEntry, ResizeObserverOptions, ResizeObserverSize};

use crate::ui::RiseScope;
use crate::ui::hooks::use_rerender;

pub use virtualizer::{Effects, Placed, ScrollAlign, Viewport, Virtualizer};

const BOTTOM_SLACK: f64 = 48.0;
const SCROLL_REST_MS: u32 = 150;

pub struct VirtualItem<T> {
    items: Rc<Vec<T>>,
    pub index: usize,
}

impl<T> Clone for VirtualItem<T> {
    fn clone(&self) -> Self {
        VirtualItem { items: self.items.clone(), index: self.index }
    }
}

impl<T> Deref for VirtualItem<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.items[self.index]
    }
}

impl<T: Clone> VirtualItem<T> {
    pub fn value(&self) -> T {
        self.items[self.index].clone()
    }
}

struct Shape {
    keys: Vec<String>,
    estimates: Vec<f64>,
}

struct Shared<T>(Rc<T>);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Shared(self.0.clone())
    }
}

impl<T> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

struct Rows(HtmlElement);

impl Viewport for Rows {
    fn max_offset(&self) -> f64 {
        f64::from(self.0.scroll_height() - self.0.client_height())
    }

    fn scroll_to(&self, offset: f64) {
        self.0.set_scroll_y(offset);
    }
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
        match self.delivering.get() {
            true => self.waiting.borrow_mut().push(row.clone()),
            false => observe_row(&self.observer, row),
        }
    }
}

fn observe_row(observer: &ResizeObserver, row: &HtmlElement) {
    let options = ResizeObserverOptions::new();
    options.set_box(ResizeObserverBoxOptions::BorderBox);
    observer.observe_with_options(row, &options);
}

impl Drop for RowObserver {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

fn measured_entry(entry: &ResizeObserverEntry) -> (HtmlElement, f64) {
    let row: HtmlElement = entry.target().unchecked_into();
    let boxed = entry.border_box_size().get(0);
    let size = match boxed.is_undefined() {
        true => f64::from(row.offset_height()),
        false => boxed.unchecked_into::<ResizeObserverSize>().block_size().round(),
    };
    (row, size)
}

fn row_index(row: &HtmlElement) -> Option<usize> {
    row.get_attribute("data-index")?.parse().ok()
}

#[derive(Clone)]
struct Machine {
    core: Rc<RefCell<Virtualizer>>,
    framed: Rc<Cell<bool>>,
    scroller: ElementRef,
    redraw: Callback<()>,
}

impl Machine {
    fn with(&self, change: impl FnOnce(&mut Virtualizer, &Rows)) {
        let Some(node) = self.scroller.get() else { return };
        let effects = {
            let mut core = self.core.borrow_mut();
            change(&mut core, &Rows(node));
            core.take_effects()
        };
        self.settle(effects);
    }

    fn settle(&self, effects: Effects) {
        if effects.render {
            self.redraw.call(());
        }
        if effects.frame && !self.framed.replace(true) {
            let machine = self.clone();
            frame(move || {
                machine.framed.set(false);
                machine.with(|core, rows| core.reconcile(jskit::time::now_ms() as f64, rows));
            });
        }
    }

    fn measure(&self, measured: Vec<(HtmlElement, f64)>, observer: &ResizeObserver) {
        self.with(|core, rows| {
            core.resized(f64::from(rows.0.client_height()));
            core.begin_batch();
            for (row, size) in measured {
                if !row.is_connected() {
                    observer.unobserve(&row);
                    continue;
                }
                if let Some(index) = row_index(&row) {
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
        let Some(index) = row_index(&row).filter(|_| row.is_connected()) else { return };
        self.with(|core, rows| {
            if core.measures_on_mount() && !core.is_measured(index) {
                core.resize_row(index, f64::from(row.offset_height()), rows);
            }
        });
    }
}

#[derive(Clone)]
pub struct VirtualScroller {
    machine: Machine,
    observer: Rc<Option<RowObserver>>,
}

impl VirtualScroller {
    pub fn rows<R>(&self, read: impl FnOnce(&mut Virtualizer) -> R) -> R {
        read(&mut self.machine.core.borrow_mut())
    }

    pub fn mounted(&self, event: &MountedEvent) {
        self.machine.mounted(event, (*self.observer).as_ref());
    }

    pub fn scroll_to_index(&self, index: usize, align: ScrollAlign) {
        self.machine.with(|core, rows| core.scroll_to_index(index, align, jskit::time::now_ms() as f64, rows));
    }
}

pub fn use_virtual_scroller(scroller: ElementRef, start: impl FnOnce() -> Virtualizer) -> VirtualScroller {
    let rerender = use_rerender();
    let redraw = use_callback(move |()| rerender.now());
    let machine = use_hook(|| Machine { core: Rc::new(RefCell::new(start())), framed: Rc::default(), scroller, redraw });
    let observer = use_hook(|| Rc::new(RowObserver::new(machine.clone())));
    let rest = use_timer();
    let scrolled = machine.clone();
    use_listener_with(Target::Element(scroller), "scroll", ListenerOptions { capture: false, passive: Some(true) }, move |_| {
        let Some(node) = scroller.get() else { return };
        let resting = scrolled.clone();
        rest.set(SCROLL_REST_MS, move || {
            if let Some(node) = resting.scroller.get() {
                resting.with(|core, rows| core.scrolled(node.scroll_y(), false, rows));
            }
        });
        scrolled.with(|core, rows| core.scrolled(node.scroll_y(), true, rows));
    });
    let sized = machine.clone();
    use_resize(scroller, move |_, height| sized.with(|core, _| core.resized(height)));
    let attaching = machine.clone();
    use_mount(move || {
        attaching.with(|core, rows| {
            core.resized(f64::from(rows.0.client_height()));
            core.attach(rows);
        })
    });
    let committing = machine.clone();
    use_after_every_render(move || committing.with(|core, rows| core.committed(rows)));
    VirtualScroller { machine, observer }
}

#[component]
pub fn VirtualList<T: Clone + PartialEq + 'static>(
    item_key: Callback<VirtualItem<T>, String>,
    estimate_size: Callback<VirtualItem<T>, f64>,
    render: Callback<VirtualItem<T>, Element>,
    #[props(into)] items: Rc<Vec<T>>,
    #[props(default)] stick_to_bottom: bool,
    class: Option<String>,
    style: Option<String>,
    #[props(default = 8)] overscan: usize,
    scroll_to_index: Option<i64>,
    #[props(default)] scroll_align: ScrollAlign,
) -> Element {
    let row = |index| VirtualItem { items: items.clone(), index };
    let shape = Shape {
        keys: (0..items.len()).map(|index| item_key.call(row(index))).collect(),
        estimates: (0..items.len()).map(|index| estimate_size.call(row(index))).collect(),
    };
    rsx! {
        VirtualRows { shape: Shared(Rc::new(shape)), items: Shared(items.clone()), render, stick_to_bottom, class, style, overscan, scroll_to_index, scroll_align }
    }
}

#[component]
fn VirtualRows<T: Clone + PartialEq + 'static>(
    shape: Shared<Shape>,
    items: Shared<Vec<T>>,
    render: Callback<VirtualItem<T>, Element>,
    stick_to_bottom: bool,
    class: Option<String>,
    style: Option<String>,
    overscan: usize,
    scroll_to_index: Option<i64>,
    scroll_align: ScrollAlign,
) -> Element {
    let scroller = use_element();
    let pinned = use_hook(|| CopyValue::new(true));
    use_listener_with(Target::Element(scroller), "scroll", ListenerOptions { capture: false, passive: Some(true) }, move |_| {
        let Some(node) = scroller.get() else { return };
        let mut pinned = pinned;
        pinned.set(f64::from(node.scroll_height()) - node.scroll_y() - f64::from(node.client_height()) <= BOTTOM_SLACK);
    });
    let list = use_virtual_scroller(scroller, Virtualizer::new);
    let drawn = use_hook(|| Rc::new(RefCell::new(None::<Shared<Shape>>)));
    let count = items.0.len();
    if drawn.borrow().as_ref() != Some(&shape) {
        list.rows(|core| core.set_rows(shape.0.keys.clone(), shape.0.estimates.clone(), overscan));
        *drawn.borrow_mut() = Some(shape.clone());
    }
    let (total, placed) = list.rows(|core| (core.total(), core.placed()));

    use_layout((stick_to_bottom, total, count), move || {
        if let Some(node) = scroller.get().filter(|_| stick_to_bottom && *pinned.peek()) {
            node.set_scroll_y(f64::from(node.scroll_height()));
        }
    });
    let seeking = list.clone();
    let reachable = count as i64 > scroll_to_index.unwrap_or(0);
    use_layout((scroll_to_index, reachable), move || {
        let Some(index) = scroll_to_index.filter(|index| *index >= 0 && reachable) else { return };
        let mut pinned = pinned;
        pinned.set(false);
        seeking.scroll_to_index(index as usize, scroll_align);
    });

    let rows = with_keys(placed, |row| shape.0.keys[row.index].clone()).into_iter().map(|(key, row)| {
        let list = list.clone();
        let content = render.call(VirtualItem { items: items.0.clone(), index: row.index });
        rsx! {
            div {
                key: "{key}",
                "data-index": "{row.index}",
                style: "position:absolute;top:{row.start}px;left:0;width:100%;isolation:isolate",
                onmounted: move |event| list.mounted(&event),
                {content}
            }
        }
    });
    rsx! {
        div { class: classes!("scroll", class), style, onmounted: scroller.mount(),
            div { style: "height:{total}px;position:relative;width:100%",
                RiseScope { on: String::new(), off: true, {rows} }
            }
        }
    }
}
