use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{HtmlElement, ResizeObserver};

use crate::element::ElementRef;
use crate::listener::{Target, use_attached, use_latest};
use crate::scope::ScopeHandle;

#[must_use]
pub struct ResizeWatch {
    observer: ResizeObserver,
    _closure: Closure<dyn Fn()>,
}

impl Drop for ResizeWatch {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

pub fn watch_resize(elements: &[&web_sys::Element], measure: impl Fn() + 'static) -> Option<ResizeWatch> {
    let scope = ScopeHandle::current();
    let closure = Closure::<dyn Fn()>::new(move || scope.run(&measure));
    let observer = ResizeObserver::new(closure.as_ref().unchecked_ref()).ok()?;
    for element in elements {
        observer.observe(element);
    }
    Some(ResizeWatch { observer, _closure: closure })
}

pub fn use_measure<D: PartialEq + Clone + 'static>(element: ElementRef, deps: D, measure: impl FnMut(HtmlElement) + 'static) {
    let latest = use_latest(measure);
    use_attached(Target::Element(element), deps, move |node, _| {
        let node: HtmlElement = node.unchecked_into();
        let run = {
            let (latest, node) = (latest.clone(), node.clone());
            Rc::new(move || latest.call(node.clone()))
        };
        run();
        let watch = watch_resize(&[&node], move || run())?;
        Some(Box::new(move || drop(watch)))
    });
}

pub fn use_resize(element: ElementRef, mut measure: impl FnMut(f64, f64) + 'static) {
    use_measure(element, (), move |node| measure(f64::from(node.client_width()), f64::from(node.client_height())));
}
