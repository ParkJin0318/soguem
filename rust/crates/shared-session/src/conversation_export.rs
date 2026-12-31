use std::rc::Rc;

use jskit::text;
use shared_base::{local_day_stamp, t, to_iso, trim_whitespaces_and_newlines};

use crate::conversation_model::{ConversationContent, ConversationItem, NoticeKind};
use crate::tool_presentation::ToolPresentation;

#[derive(Clone, Copy, Debug)]
pub struct ConversationExportInput<'a> {
    pub title: &'a str,
    pub cwd: Option<&'a str>,
    pub exported_at: i64,
    pub items: &'a [Rc<ConversationItem>],
}

pub fn conversation_markdown(input: &ConversationExportInput) -> String {
    let mut lines = vec![format!("# {}", input.title), String::new()];
    lines.extend(input.cwd.map(|cwd| t!("- Folder: {cwd}", cwd = cwd)));
    lines.push(t!("- Exported at: {exportedAt}", exportedAt = to_iso(input.exported_at)));
    lines.push(String::new());
    let mut block = |parts: &[&str]| lines.extend(parts.iter().flat_map(|part| [(*part).to_owned(), String::new()]));
    let mut agent_speaks = false;
    for item in input.items.iter().filter(|item| item.parent_tool_use_id.is_none()) {
        match &item.content {
            ConversationContent::User { text } => {
                let text = trim_whitespaces_and_newlines(text);
                if !text.is_empty() {
                    block(&[&t!("## User"), text]);
                    agent_speaks = false;
                }
            }
            ConversationContent::Assistant { text, .. } => {
                let text = trim_whitespaces_and_newlines(text);
                if !text.is_empty() {
                    block(if agent_speaks { &[] } else { &["## Claude"] });
                    block(&[text]);
                    agent_speaks = true;
                }
            }
            ConversationContent::Tool { call } => {
                block(if agent_speaks { &[] } else { &["## Claude"] });
                let tool = ToolPresentation::one_line(&ToolPresentation::title(&call.name), &call.input, call.facts.as_ref());
                block(&[&t!("> Tool · {tool}", tool = tool)]);
                agent_speaks = true;
            }
            ConversationContent::Notice { notice } if !matches!(notice.kind, NoticeKind::TurnStats | NoticeKind::Info) => {
                block(&[&format!("*{}*", notice.text)]);
            }
            _ => {}
        }
    }
    format!("{}\n", text::trim_end(&lines.join("\n")))
}

pub fn export_file_name(title: &str, exported_at: i64) -> String {
    let mut slug = String::with_capacity(title.len());
    for char in text::trim(title).chars() {
        if !(text::is_space(char) || r#"\/:*?"<>|-"#.contains(char)) {
            slug.push(char);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.strip_prefix('-').unwrap_or(&slug);
    let slug = text::slice(slug.strip_suffix('-').unwrap_or(slug), 0, 60);
    format!("{}-{}.md", local_day_stamp(exported_at), if slug.is_empty() { "conversation" } else { slug })
}

pub fn last_reply_text<T: AsRef<ConversationItem>>(items: &[T], back: usize) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    let mut seen = 0;
    for item in items.iter().rev().map(AsRef::as_ref) {
        match &item.content {
            ConversationContent::User { .. } if !parts.is_empty() => {
                seen += 1;
                if seen == back {
                    break;
                }
                parts.clear();
            }
            ConversationContent::Assistant { text, .. } if item.parent_tool_use_id.is_none() => {
                parts.extend(Some(trim_whitespaces_and_newlines(text)).filter(|text| !text.is_empty()));
            }
            _ => {}
        }
    }
    if !parts.is_empty() && seen < back {
        seen += 1;
    }
    parts.reverse();
    (!parts.is_empty() && seen == back).then(|| parts.join("\n\n"))
}
