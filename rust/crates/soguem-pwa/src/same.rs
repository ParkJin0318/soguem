use std::cell::RefCell;
use std::ops::Deref;
use std::rc::Rc;

use ui_base::prelude::*;

pub struct Same<T: ?Sized>(pub Rc<T>);

impl<T: ?Sized> Clone for Same<T> {
    fn clone(&self) -> Self {
        Same(self.0.clone())
    }
}

impl<T: ?Sized> PartialEq for Same<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl<T: ?Sized> Deref for Same<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: ?Sized> From<Rc<T>> for Same<T> {
    fn from(value: Rc<T>) -> Self {
        Same(value)
    }
}

impl<T> From<T> for Same<T> {
    fn from(value: T) -> Self {
        Same(Rc::new(value))
    }
}

pub fn use_derived<D: PartialEq + 'static, T: 'static>(deps: D, compute: impl FnOnce(&D) -> T) -> Same<T> {
    let held = use_hook(|| Rc::new(RefCell::new(None::<(D, Same<T>)>)));
    if let Some((_, value)) = held.borrow().as_ref().filter(|(known, _)| *known == deps) {
        return value.clone();
    }
    let value = Same::from(compute(&deps));
    *held.borrow_mut() = Some((deps, value.clone()));
    value
}
