use std::rc::Rc;

use dioxus::core::{Runtime, ScopeId};
use dioxus::prelude::*;

#[derive(Clone)]
pub struct ScopeHandle {
    runtime: Option<Rc<Runtime>>,
    scope: ScopeId,
}

impl ScopeHandle {
    pub fn current() -> Self {
        let runtime = Runtime::try_current();
        let scope = runtime.as_ref().and_then(|runtime| runtime.try_current_scope_id()).unwrap_or(ScopeId::ROOT);
        ScopeHandle { runtime, scope }
    }

    pub fn root() -> Self {
        ScopeHandle { runtime: Runtime::try_current(), scope: ScopeId::ROOT }
    }

    pub fn run<R>(&self, f: impl FnOnce() -> R) -> R {
        match &self.runtime {
            Some(runtime) => runtime.in_scope(self.scope, f),
            None => f(),
        }
    }

    pub fn once(&self, f: impl FnOnce() + 'static) -> impl FnOnce() + 'static {
        let handle = self.clone();
        let alive = handle.runtime.is_some().then(|| handle.run(|| CopyValue::new(())));
        move || {
            if let Some(token) = alive {
                if token.try_peek().is_err() {
                    return;
                }
                token.manually_drop();
            }
            handle.run(f);
        }
    }
}
