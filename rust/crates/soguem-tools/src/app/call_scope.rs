use std::cell::Cell;
use std::rc::Rc;

use super::client::AppTransport;
use crate::core::io::CliIO;

pub struct CallScope {
    pub io: Rc<dyn CliIO>,
    pub quiet: bool,
    pub cwd: String,
    pub transport: Option<AppTransport>,
    pub noted: Cell<bool>,
}

impl CallScope {
    pub fn new(io: Rc<dyn CliIO>, quiet: bool, cwd: &str) -> Self {
        CallScope { io, quiet, cwd: cwd.to_owned(), transport: None, noted: Cell::new(false) }
    }
}

tokio::task_local! {
    static SCOPE: Rc<CallScope>;
}

pub async fn with_call_scope<T>(scope: CallScope, work: impl Future<Output = T>) -> T {
    SCOPE.scope(Rc::new(scope), work).await
}

pub fn call_scope() -> Option<Rc<CallScope>> {
    SCOPE.try_with(Rc::clone).ok()
}
