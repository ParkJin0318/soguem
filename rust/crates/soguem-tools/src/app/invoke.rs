use std::cell::Cell;
use std::rc::Rc;

use jskit::Result;

use super::call_scope::{CallScope, with_call_scope};
use super::client::AppTransport;
use crate::core::command::{BoundArgs, CommandDef, Ctx, Flags, bind_args, pass_args};
use crate::core::globals::global_flags;
use crate::core::io::CliIO;
use crate::core::output::{DEFAULT_SPOOL_THRESHOLD, OutputOptions, resolve_format};
use crate::core::paths::current_dir;

#[derive(Clone, Default)]
pub struct InvokeScope {
    pub cwd: Option<String>,
    pub transport: Option<AppTransport>,
}

pub async fn invoke(cmd: &CommandDef, argv: &[String], depth: usize, place: &str, io: Rc<dyn CliIO>, scope: InvokeScope) -> Result<i32> {
    let globals = global_flags();
    let (bound, depth) =
        if cmd.passthrough { (pass_args(argv, &place.split(' ').collect::<Vec<_>>(), &globals), 0) } else { (bind_args(cmd, argv, &globals, place)?, depth) };
    let BoundArgs { positional, flags } = bound;
    let out = output_options(&flags, cmd, &io)?;
    let quiet = out.quiet;
    let ctx = Rc::new(Ctx {
        positional: positional.into_iter().skip(depth).collect(),
        confirm: flags.bool("confirm")?,
        dry_run: flags.bool("dry-run")?,
        flags,
        out,
        io: io.clone(),
        exit_code: Cell::new(None),
    });
    let cwd = match scope.cwd {
        Some(cwd) => cwd,
        None => current_dir()?,
    };
    let call = CallScope { transport: scope.transport, ..CallScope::new(io, quiet, &cwd) };
    with_call_scope(call, (cmd.run)(ctx.clone())).await?;
    Ok(ctx.exit_code.get().unwrap_or(0))
}

fn output_options(flags: &Flags, cmd: &CommandDef, io: &Rc<dyn CliIO>) -> Result<OutputOptions> {
    let format = resolve_format(flags.str("format")?.as_deref(), &cmd.flags)?;
    let spool_disabled = flags.has("spool")? && !flags.bool_or("spool", true)?;
    Ok(OutputOptions {
        format,
        fields: flags.list("fields")?,
        limit: flags.num("limit")?,
        spool_threshold: if spool_disabled { 0.0 } else { flags.num("spool-threshold")?.unwrap_or(DEFAULT_SPOOL_THRESHOLD) },
        quiet: flags.bool("quiet")?,
        io: io.clone(),
    })
}
