use std::any::{Any, TypeId};
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::Result;
use jskit::rt::{LocalFuture, ready};

use super::services::BaseServices;

pub trait AppModule: 'static {
    fn name(&self) -> &str;

    fn offers(self: Rc<Self>) -> Parts {
        Parts::new()
    }

    fn bootstrapped(self: Rc<Self>) -> LocalFuture<Result<()>> {
        ready(Ok(()))
    }

    fn assembled(self: Rc<Self>, _services: Rc<BaseServices>) -> LocalFuture<Result<()>> {
        ready(Ok(()))
    }

    fn reload(self: Rc<Self>) -> LocalFuture<Result<()>> {
        ready(Ok(()))
    }

    fn client_quitting(self: Rc<Self>) -> LocalFuture<Result<()>> {
        ready(Ok(()))
    }

    fn shutdown(self: Rc<Self>) -> LocalFuture<Result<()>> {
        ready(Ok(()))
    }
}

#[derive(Clone, Default)]
pub struct Parts(IndexMap<TypeId, Rc<dyn Any>>);

impl Parts {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with<T: ?Sized + 'static>(mut self, part: Rc<T>) -> Self {
        self.0.insert(TypeId::of::<T>(), Rc::new(part));
        self
    }

    pub fn get<T: ?Sized + 'static>(&self) -> Option<Rc<T>> {
        self.0.get(&TypeId::of::<T>())?.downcast_ref::<Rc<T>>().cloned()
    }
}

pub struct NamedModule(String);

impl NamedModule {
    pub fn new(name: impl Into<String>) -> Rc<Self> {
        Rc::new(NamedModule(name.into()))
    }
}

impl AppModule for NamedModule {
    fn name(&self) -> &str {
        &self.0
    }
}
