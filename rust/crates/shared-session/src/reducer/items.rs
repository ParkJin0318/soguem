use std::rc::Rc;

use crate::conversation_model::{ConversationContent, ConversationItem, ConversationModel, Notice, NoticeKind, ToolCall, ToolCallState, new_conversation_item};

pub fn append(item: ConversationItem, model: &mut ConversationModel) {
    Rc::make_mut(&mut model.index_by_id).insert(item.id.clone(), model.items.len());
    model.items.push(Rc::new(item));
}

pub fn reindex(model: &mut ConversationModel) {
    model.index_by_id = Rc::new(model.items.iter().enumerate().map(|(index, item)| (item.id.clone(), index)).collect());
}

pub fn update_tool(id: &str, model: &mut ConversationModel, change: impl FnOnce(&mut ToolCall)) {
    let Some(item) = model.index_by_id.get(id).and_then(|index| model.items.get_mut(*index)) else { return };
    if item.call().is_none() {
        return;
    }
    if let ConversationContent::Tool { call } = &mut Rc::make_mut(item).content {
        change(Rc::make_mut(call));
    }
}

pub fn append_notice(prefix: &str, kind: NoticeKind, text: String, model: &mut ConversationModel) {
    let id = format!("{prefix}-{}-{}", model.revision, model.items.len());
    append(new_conversation_item(id, ConversationContent::Notice { notice: Notice { kind, text } }), model);
}

pub fn finish_streaming(model: &mut ConversationModel) {
    for item in &mut model.items {
        match &item.content {
            ConversationContent::Assistant { is_streaming: true, .. } | ConversationContent::Thinking { is_streaming: true, .. } => {
                stop_streaming(Rc::make_mut(item));
            }
            ConversationContent::Tool { call } if call.state == ToolCallState::Composing => fail_call(Rc::make_mut(item)),
            _ => {}
        }
    }
    forget_stream(model);
}

pub fn stop_streaming(item: &mut ConversationItem) {
    if let ConversationContent::Assistant { is_streaming, .. } | ConversationContent::Thinking { is_streaming, .. } = &mut item.content {
        *is_streaming = false;
    }
}

pub fn fail_call(item: &mut ConversationItem) {
    if let ConversationContent::Tool { call } = &mut item.content {
        Rc::make_mut(call).state = ToolCallState::Failed;
    }
}

pub fn forget_stream(model: &mut ConversationModel) {
    model.streaming_item_id = None;
    model.streaming_message_id = None;
    model.streaming_parent_id = None;
}

pub fn last_item_is_error_notice(model: &ConversationModel) -> bool {
    model.items.last().is_some_and(|item| matches!(&item.content, ConversationContent::Notice { notice } if notice.kind == NoticeKind::Error))
}

pub fn last_notice_is_interrupt(model: &ConversationModel) -> bool {
    for item in model.items.iter().rev() {
        match &item.content {
            ConversationContent::Notice { notice } => return notice.kind == NoticeKind::Interrupted,
            ConversationContent::User { .. } => return false,
            _ => {}
        }
    }
    false
}
