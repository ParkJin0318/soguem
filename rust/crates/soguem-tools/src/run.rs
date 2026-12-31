use std::rc::Rc;

use jskit::Result;

use crate::app::invoke::{InvokeScope, invoke};
use crate::core::command::{BoundArgs, NamespaceDef, booleans_of, parse_argv, render_command_help, render_namespace_help};
use crate::core::errors::{report_error, usage_error};
use crate::core::globals::{global_aliases, global_flags};
use crate::core::io::CliIO;
use crate::registry::{global_help, namespaces, top_level, version};

pub async fn run(argv: &[String], io: Rc<dyn CliIO>) -> i32 {
    match dispatch(argv, io.clone()).await {
        Ok(code) => code,
        Err(error) => report_error(&error, io.as_ref()),
    }
}

async fn dispatch(argv: &[String], io: Rc<dyn CliIO>) -> Result<i32> {
    let BoundArgs { positional, flags } = parse_argv(argv, &global_aliases(), Some(&booleans_of(&global_flags())));
    let say = |text: String| {
        io.stdout(&format!("{text}\n"));
        Ok(0)
    };

    if flags.bool("version")? {
        return say(version());
    }
    let Some(head) = positional.first() else { return say(global_help()) };
    let help = flags.bool("help")?;

    let top = top_level();
    if let Some(cmd) = top.iter().find(|cmd| cmd.name == *head) {
        if help {
            return say(render_command_help(&NamespaceDef { name: String::new(), summary: String::new(), commands: Vec::new() }, cmd));
        }
        return invoke(cmd, argv, 1, head, io, InvokeScope::default()).await;
    }

    let spaces = namespaces();
    let Some(ns) = spaces.iter().find(|ns| ns.name == *head) else {
        let names: Vec<&str> = spaces.iter().map(|ns| ns.name.as_str()).chain(top.iter().map(|cmd| cmd.name.as_str())).collect();
        return Err(usage_error(&format!("알 수 없는 커맨드: {head}"), Some(&format!("사용 가능: {} (전체 목록은 `soguem commands`)", names.join(", ")))));
    };

    let Some(name) = positional.get(1).filter(|name| !name.is_empty()) else { return say(render_namespace_help(ns)) };
    let Some(cmd) = ns.commands.iter().find(|cmd| cmd.name == *name) else {
        let names: Vec<&str> = ns.commands.iter().map(|cmd| cmd.name.as_str()).collect();
        return Err(usage_error(&format!("{}에 없는 커맨드: {name}", ns.name), Some(&format!("사용 가능: {}", names.join(", ")))));
    };
    if help {
        return say(render_command_help(ns, cmd));
    }
    invoke(cmd, argv, 2, &format!("{} {}", ns.name, cmd.name), io, InvokeScope::default()).await
}
