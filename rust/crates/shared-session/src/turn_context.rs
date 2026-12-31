use jskit::text;
use serde::{Deserialize, Serialize};

use crate::handoff::strip_handoff;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellRecord {
    pub command: String,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnContext {
    pub text: String,
    pub shells: Vec<ShellRecord>,
}

pub fn escape_shell_output(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn unescape_shell_output(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

pub fn shell_record_context(record: &ShellRecord) -> String {
    format!(
        "<bash-input>{}</bash-input>\n<bash-stdout>{}</bash-stdout><bash-stderr>{}</bash-stderr>",
        record.command,
        escape_shell_output(&record.stdout),
        escape_shell_output(&record.stderr)
    )
}

fn leading_tag<'a>(text: &'a str, open: &str, close: &str) -> Option<(&'a str, &'a str)> {
    text.strip_prefix(open)?.split_once(close)
}

pub fn split_turn_context(text: &str) -> TurnContext {
    let mut shells: Vec<ShellRecord> = Vec::new();
    let mut rest = text.to_owned();
    let mut stripped = false;
    loop {
        let head = text::trim_start(&rest);
        if let Some(body) = head.strip_prefix("<system-reminder>") {
            let Some((_, after)) = body.split_once("</system-reminder>") else { break };
            rest = after.to_owned();
            stripped = true;
            continue;
        }
        let handed = strip_handoff(head);
        if handed != head {
            rest = handed.to_string();
            stripped = true;
            continue;
        }
        if let Some((command, after)) = leading_tag(head, "<bash-input>", "</bash-input>") {
            shells.push(ShellRecord { command: command.to_owned(), ..ShellRecord::default() });
            rest = after.to_owned();
            stripped = true;
            continue;
        }
        let Some(last) = shells.last_mut() else { break };
        if let Some((body, after)) = leading_tag(head, "<bash-stdout>", "</bash-stdout>") {
            last.stdout = unescape_shell_output(body);
            rest = after.to_owned();
        } else if let Some((body, after)) = leading_tag(head, "<bash-stderr>", "</bash-stderr>") {
            last.stderr = unescape_shell_output(body);
            rest = after.to_owned();
        } else {
            break;
        }
    }
    TurnContext { text: if stripped { text::trim_start(&rest) } else { text }.to_owned(), shells }
}
