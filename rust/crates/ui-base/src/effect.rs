use std::cell::RefCell;
use std::rc::Rc;

use dioxus::core::{queue_effect, use_drop};
use dioxus::prelude::*;

use crate::launch::unheard;
use crate::scope::ScopeHandle;

pub type Cleanup = Box<dyn FnOnce()>;

pub trait IntoCleanup {
    fn into_cleanup(self) -> Option<Cleanup>;
}

impl IntoCleanup for () {
    fn into_cleanup(self) -> Option<Cleanup> {
        None
    }
}

impl<F: FnOnce() + 'static> IntoCleanup for F {
    fn into_cleanup(self) -> Option<Cleanup> {
        Some(Box::new(self))
    }
}

impl<C: IntoCleanup> IntoCleanup for Option<C> {
    fn into_cleanup(self) -> Option<Cleanup> {
        self.and_then(IntoCleanup::into_cleanup)
    }
}

#[derive(Default)]
pub(crate) struct CleanupSlot(RefCell<Option<Cleanup>>);

impl CleanupSlot {
    pub(crate) fn replace(&self, run: impl FnOnce() -> Option<Cleanup>) {
        self.clear();
        let next = run();
        *self.0.borrow_mut() = next;
    }

    pub(crate) fn clear(&self) {
        let cleanup = self.0.borrow_mut().take();
        if let Some(cleanup) = cleanup {
            cleanup();
        }
    }
}

pub(crate) fn use_cleanup_slot() -> Rc<CleanupSlot> {
    let slot = use_hook(|| Rc::new(CleanupSlot::default()));
    let held = slot.clone();
    use_drop(move || held.clear());
    slot
}

pub fn use_layout<D: PartialEq + 'static, C: IntoCleanup>(deps: D, effect: impl FnOnce() -> C + 'static) {
    let slot = use_cleanup_slot();
    let known = use_hook(|| Rc::new(RefCell::new(None::<D>)));
    let changed = known.borrow().as_ref() != Some(&deps);
    if changed {
        *known.borrow_mut() = Some(deps);
        queue_layout(slot, effect);
    }
}

thread_local! {
    static LEAVING: RefCell<Vec<Cleanup>> = const { RefCell::new(Vec::new()) };
}

fn queue_layout<C: IntoCleanup>(slot: Rc<CleanupSlot>, effect: impl FnOnce() -> C + 'static) {
    let scope = ScopeHandle::current();
    let (leaving, left) = (scope.clone(), slot.clone());
    LEAVING.with_borrow_mut(|waiting| waiting.push(Box::new(move || leaving.run(|| left.clear()))));
    queue_effect(move || {
        unheard(|| LEAVING.take().into_iter().for_each(|leave| leave()));
        scope.run(|| slot.replace(|| effect().into_cleanup()));
    });
}

pub fn use_mount<C: IntoCleanup>(effect: impl FnOnce() -> C + 'static) {
    use_layout((), effect);
}

pub fn use_after_every_render<C: IntoCleanup>(effect: impl FnOnce() -> C + 'static) {
    let slot = use_cleanup_slot();
    queue_layout(slot, effect);
}
