use std::rc::Rc;

use jskit::Result;
use serde::Serialize;
use serde::de::DeserializeOwned;
use server_data::with_call;
use shared_protocol::{CliCall, DryRunAbort};
use zodlite::Schema;

use crate::host::app_host::AppHost;

pub struct Gateway {
    host: Rc<AppHost>,
}

pub fn gateway_on(host: &Rc<AppHost>) -> Gateway {
    Gateway { host: host.clone() }
}

impl Gateway {
    pub fn op<A, R>(&self, name: &str, schema: Schema, handler: impl AsyncFn(A, CliCall) -> Result<R> + 'static) -> Result<()>
    where
        A: DeserializeOwned + 'static,
        R: Serialize + 'static,
    {
        self.host.cli(name, schema, async move |args: A, call: CliCall| with_call(call.clone(), || handler(args, call)).await)
    }
}

pub fn confirm_or_preview(confirm: Option<bool>, action: &str, preview: Option<&str>) -> Result<()> {
    if confirm == Some(true) {
        return Ok(());
    }
    let shown = preview.filter(|preview| !preview.is_empty()).map(|preview| format!("\n\n{preview}")).unwrap_or_default();
    Err(DryRunAbort::new(format!("dry-run: {action}{shown}\n\n실제로 실행하려면 --confirm 을 붙이세요.")).into())
}
