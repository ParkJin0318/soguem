use jskit::regex::js;
use jskit::text;

use super::shell_words::{base_name, may_match, shell_segments};
use super::soguem_send::without_literal_heredocs;

#[derive(Clone, Copy, Debug)]
pub struct CliShellSpec {
    pub program: &'static str,
    pub reads: &'static [&'static str],
    pub value_flags: &'static [&'static str],
}

pub type CliActionCheck = Box<dyn Fn(&str) -> bool + Send + Sync>;

const APPENDING_RUNNERS: &[&str] =
    &["xargs", "sudo", "doas", "exec", "eval", "nice", "timeout", "gtimeout", "caffeinate", "watch", "parallel", "unbuffer", "stdbuf", "script", "find"];
const PACKAGE_RUNNERS: &[&str] = &["npx", "bunx", "npm", "pnpm", "yarn", "bun"];
const STRING_RUNNERS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh", "fish", "eval", "ssh", "osascript", "watch", "su", "sudo"];

enum Subcommand {
    Missing,
    Unreadable,
    Named(String),
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for char in text.chars() {
        if ".*+?^${}()|[]\\".contains(char) {
            out.push('\\');
        }
        out.push(char);
    }
    out
}

fn subcommand(value_flags: &[&str], rest: &[String], expanded: &[bool]) -> Subcommand {
    let mut words = rest.iter().zip(expanded);
    while let Some((word, expanded)) = words.next() {
        if *expanded {
            return Subcommand::Unreadable;
        }
        if !word.starts_with('-') {
            return Subcommand::Named(word.to_lowercase());
        }
        if value_flags.contains(&word.as_str()) {
            words.next();
        }
    }
    Subcommand::Missing
}

pub fn cli_action_check(spec: CliShellSpec) -> CliActionCheck {
    let program = spec.program.to_lowercase();
    let reads = spec.reads.iter().map(|name| escaped(&name.to_ascii_lowercase())).collect::<Vec<_>>().join("|");
    let nested_action = js(&format!(r#"(?:^|[\s;&|(`'"/]){}\s+(?!(?:{reads})(?:\s|$))\S"#, escaped(&program)), "");
    let acts = move |text: &str| may_match(&nested_action, &text.to_ascii_lowercase());

    Box::new(move |command| {
        if !command.to_lowercase().contains(&program) {
            return false;
        }
        let visible = without_literal_heredocs(command);
        if !visible.to_lowercase().contains(&program) {
            return false;
        }
        let Some(segments) = shell_segments(&visible) else { return acts(&visible) };
        for segment in &segments {
            let words = &segment.words;
            let Some(head) = segment.head() else { continue };
            let first = base_name(&words[head]);
            if STRING_RUNNERS.contains(&first.as_str()) && words.iter().any(|word| word.contains(text::is_space) && acts(word)) {
                return true;
            }
            for index in (head..words.len()).filter(|index| base_name(&words[*index]) == program) {
                let wrapped = index > head;
                let appending = wrapped && APPENDING_RUNNERS.contains(&first.as_str());
                if wrapped && !appending && !PACKAGE_RUNNERS.contains(&first.as_str()) {
                    continue;
                }
                let acting = match subcommand(spec.value_flags, &words[index + 1..], &segment.expanded[index + 1..]) {
                    Subcommand::Unreadable => true,
                    Subcommand::Named(name) => !spec.reads.contains(&name.as_str()),
                    Subcommand::Missing => appending || segment.opens_subshell(),
                };
                if acting {
                    return true;
                }
            }
        }
        false
    })
}
