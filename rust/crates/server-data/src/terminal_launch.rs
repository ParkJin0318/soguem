use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::rc::Rc;

use jskit::{Result, bail, text};
use shared_base::t;

use crate::process_runner::{ProcessRunOptions, ProcessRunning, ShellProcessRunner, succeeded};
use crate::sys::{join, system_error, tmpdir};

#[derive(Clone)]
pub struct TerminalSeams {
    pub directory: String,
    pub runner: Rc<dyn ProcessRunning>,
    pub name: Rc<dyn Fn() -> String>,
}

impl Default for TerminalSeams {
    fn default() -> Self {
        TerminalSeams {
            directory: join(&[&tmpdir(), "soguem-terminal"]),
            runner: Rc::new(ShellProcessRunner),
            name: Rc::new(|| uuid::Uuid::new_v4().to_string()),
        }
    }
}

pub fn terminal_script(command: &str) -> String {
    [
        "#!/bin/zsh".to_owned(),
        format!("print -r -- '{}'", format!("$ {command}").replace('\'', "'\\''")),
        command.to_owned(),
        "code=$?".to_owned(),
        "print".to_owned(),
        t!("if [ $code -eq 0 ]; then print \"Done. You can close this window.\"; else print \"Failed (exit code $code).\"; fi"),
        "rm -f -- \"$0\"".to_owned(),
        String::new(),
    ]
    .join("\n")
}

fn write_script(directory: &str, file: &str, script: &str) -> Result<()> {
    let failed = |error: std::io::Error, call: &str, path: &str| system_error(&error, call, &format!("'{path}'"));
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(directory).map_err(|error| failed(error, "mkdir", directory))?;
    let mut target = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o700).open(file).map_err(|error| failed(error, "open", file))?;
    std::io::Write::write_all(&mut target, script.as_bytes()).map_err(|error| failed(error, "write", file))?;
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o700)).map_err(|error| failed(error, "chmod", file))?;
    Ok(())
}

pub async fn run_in_terminal(command: &str, seams: TerminalSeams) -> Result<()> {
    let file = join(&[&seams.directory, &format!("{}.command", (seams.name)())]);
    write_script(&seams.directory, &file, &terminal_script(command))?;
    let options = ProcessRunOptions { timeout: Some(15.0), ..Default::default() };
    let result = seams.runner.run("/usr/bin/open", &[&file], options).await?;
    if !succeeded(&result) {
        bail!("{}", t!("Couldn't open Terminal. {stderr}", stderr = text::trim(&result.stderr)));
    }
    Ok(())
}
