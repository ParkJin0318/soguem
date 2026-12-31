use std::rc::Rc;

use jskit::text;
use shared_base::t;

use crate::background_work::is_subagent_call;
use crate::conversation_model::{ConversationContent, ConversationItem, Notice, NoticeKind, item_duration, new_conversation_item};
use crate::tool_catalog::ToolCatalog;
use crate::transcript_layout::DurationFormat;

#[derive(Clone, Debug, PartialEq)]
pub struct SubagentView {
    pub title: String,
    pub subtitle: Option<String>,
    pub items: Vec<Rc<ConversationItem>>,
    pub needs_fetch: bool,
}

pub fn subagent_view(items: &[Rc<ConversationItem>], tool_use_id: &str, running: bool, fetched: Option<&[Rc<ConversationItem>]>) -> Option<SubagentView> {
    let card = items.iter().find(|item| item.id == tool_use_id)?;
    let call = card.call()?;
    let in_model: Vec<&Rc<ConversationItem>> = items.iter().filter(|item| item.parent_tool_use_id.as_deref() == Some(tool_use_id)).collect();
    if in_model.is_empty() && !is_subagent_call(call) {
        return None;
    }
    let launch = call.subagent.as_ref();
    let title = launch
        .and_then(|launch| launch.task.clone())
        .or_else(|| ToolCatalog::display(call).target)
        .or_else(|| call.title.clone())
        .unwrap_or_else(|| t!("Subagent"));
    let named = launch.into_iter().flat_map(|launch| [&launch.kind, &launch.model]).flatten().filter(|part| !part.is_empty());
    let subtitle = named.map(String::as_str).collect::<Vec<_>>().join(" · ");

    let needs_fetch = in_model.is_empty() && fetched.is_none();
    let inner: Vec<&Rc<ConversationItem>> = if in_model.is_empty() { fetched.unwrap_or_default().iter().collect() } else { in_model };
    let mut out = Vec::with_capacity(inner.len() + 3);
    let prompt = launch.and_then(|launch| launch.prompt.as_deref()).map(text::trim).unwrap_or_default();
    if !prompt.is_empty() {
        let mut item = new_conversation_item(format!("{tool_use_id}:prompt"), ConversationContent::User { text: prompt.to_owned() });
        item.started_at = card.started_at;
        out.push(Rc::new(item));
    }
    out.extend(inner.iter().map(|child| match child.parent_tool_use_id {
        None => Rc::clone(child),
        Some(_) => Rc::new(ConversationItem { parent_tool_use_id: None, ..ConversationItem::clone(child) }),
    }));
    if !running {
        let result = call.result.as_deref().map(text::trim).unwrap_or_default();
        let last = inner.iter().rev().find_map(|item| match &item.content {
            ConversationContent::Assistant { text, .. } => Some(text::trim(text)),
            _ => None,
        });
        if !result.is_empty() && result != last.unwrap_or_default() {
            let content = ConversationContent::Assistant { text: result.to_owned(), is_streaming: false };
            let mut item = new_conversation_item(format!("{tool_use_id}:report"), content);
            item.started_at = card.finished_at;
            item.finished_at = card.finished_at;
            out.push(Rc::new(item));
        }
        let tools = inner.iter().filter(|item| item.call().is_some()).count();
        let used = (tools > 0).then(|| t!("{tools, plural, one {# tool use} other {# tool uses}}", tools = tools));
        let stats: Vec<String> = used.into_iter().chain(item_duration(card).map(DurationFormat::short)).collect();
        if !stats.is_empty() {
            let notice = Notice { kind: NoticeKind::TurnStats, text: stats.join(" · ") };
            out.push(Rc::new(new_conversation_item(format!("{tool_use_id}:stats"), ConversationContent::Notice { notice })));
        }
    }
    let first = title.split('\n').next().unwrap_or_default();
    Some(SubagentView { title: text::slice(first, 0, 120).to_owned(), subtitle: (!subtitle.is_empty()).then_some(subtitle), items: out, needs_fetch })
}
