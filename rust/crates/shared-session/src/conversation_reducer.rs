use std::collections::HashSet;
use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jskit::{json, text, time};
use serde_json::{Map, Value, json};
use shared_base::t;

use crate::attachments::{AttachedFile, split_attachments};
use crate::auto_continuation::auto_continuation_display;
use crate::command_card::CommandCard;
use crate::conversation_model::{
    ConversationContent, ConversationItem, ConversationModel, ImageRef, ImageStore, Notice, NoticeKind, QueuedMessage, StoredImage, ToolCall, ToolCallState,
    USER_SHELL_TOOL, item_by_id, new_conversation_item, new_conversation_model, new_tool_call, store_image,
};
use crate::conversation_presentation::{TurnStats, turn_stats_label};
use crate::delegate::worker_prompt_display;
use crate::json_value::{jget, jstr, jstring};
use crate::pending_interaction::{PendingInteraction, new_elicitation_pending, new_permission_pending, pending_tool_use_id};
use crate::reducer::items::{
    append, append_notice, fail_call, finish_streaming, forget_stream, last_item_is_error_notice, last_notice_is_interrupt, reindex, stop_streaming,
    update_tool,
};
use crate::spawn_task::peer_prompt_display;
use crate::task_entry::TaskEntry;
use crate::tool_presentation::ToolPresentation;
use crate::turn_box::{UPDATE_PLAN_FULL_NAME, WRAP_UP_FULL_NAME, apply_plan_update, complete_plan};
use crate::turn_context::{ShellRecord, split_turn_context};
use crate::{
    AgentKind, BackgroundTaskState, BackgroundTaskUpdate, CompactionStatus, ContextUsage, ElicitationRequest, ImageAttachment, McpServerState, NoticeSeverity,
    PermissionRequest, SessionConfigOption, SessionMode, SessionUpdate, SubagentLaunch, ToolCallUpdate, ToolKind, ToolStatus, TurnUsage,
    apply_background_update, config_by_category, stop_background_prompt_display,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionReadyModes {
    pub current: Option<String>,
    pub modes: Vec<SessionMode>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionReady {
    pub session_id: String,
    pub agent: AgentKind,
    pub modes: Option<SessionReadyModes>,
    pub config_options: Option<Vec<SessionConfigOption>>,
}

#[derive(Clone, Debug)]
pub enum ConversationEvent {
    Update { update: SessionUpdate },
    SessionReady { ready: SessionReady },
    Replay { active: bool },
    Carried { items: Vec<Rc<ConversationItem>>, images: Option<ImageStore> },
    LocalUser { id: String, text: String, image_count: Option<i64>, images: Option<Vec<ImageAttachment>> },
    TurnStarted,
    TurnEnded { stop_reason: String, usage: Option<TurnUsage>, duration_ms: Option<i64> },
    TurnFailed { message: String },
    Permission { request_id: String, request: PermissionRequest },
    Elicitation { request_id: String, elicitation: ElicitationRequest },
    Pending { pending: Rc<PendingInteraction> },
    Resolved { request_id: String },
    ProcessExited { code: i64 },
    LocalNotice { notice: Notice },
    LocalTool { call: Rc<ToolCall> },
    LocalCard { id: String, card: CommandCard },
    Cwd { cwd: String },
    SubagentReplay { parent_tool_use_id: String, updates: Vec<SessionUpdate> },
    McpServers { servers: Vec<McpServerState> },
    BackgroundTask { update: BackgroundTaskUpdate },
    Queue { message: Rc<QueuedMessage> },
    Unqueue { id: String },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettleScope {
    Asked,
    All,
}

const LOCAL_COMPACTION: &str = "local";

pub struct ConversationReducer;

impl ConversationReducer {
    pub fn apply(event: ConversationEvent, model: &mut ConversationModel, at: i64) {
        let first_new = model.items.len();
        if !apply_event(event, model, at) {
            return;
        }
        for item in model.items.iter_mut().skip(first_new).filter(|item| item.started_at.is_none()) {
            Rc::make_mut(item).started_at = Some(at);
        }
        model.revision += 1;
    }

    pub fn replay(updates: impl IntoIterator<Item = SessionUpdate>) -> ConversationModel {
        let mut model = new_conversation_model();
        let at = time::now_ms();
        Self::apply(ConversationEvent::Replay { active: true }, &mut model, at);
        for update in updates {
            Self::apply(ConversationEvent::Update { update }, &mut model, at);
        }
        Self::apply(ConversationEvent::Replay { active: false }, &mut model, at);
        model
    }
}

fn is_compact_command(text: &str) -> bool {
    text.strip_prefix("/compact").is_some_and(|rest| rest.chars().next().is_none_or(text::is_space))
}

fn is_pending(model: &ConversationModel, request_id: &str) -> bool {
    model.pending.iter().any(|pending| pending.request_id() == request_id)
}

fn start_turn(model: &mut ConversationModel, at: i64) {
    model.status.is_turn_active = true;
    model.status.turn_started_at = Some(at);
    model.status.prompt_suggestion = None;
}

fn stop_turn(model: &mut ConversationModel) {
    model.status.is_turn_active = false;
    model.status.turn_started_at = None;
}

fn apply_event(event: ConversationEvent, model: &mut ConversationModel, at: i64) -> bool {
    match event {
        ConversationEvent::Update { update } => apply_update(update, model, at),
        ConversationEvent::SessionReady { ready } => {
            model.status.session_id = Some(ready.session_id);
            model.status.agent = Some(ready.agent);
            model.status.is_starting = None;
            if let Some(SessionReadyModes { current, modes }) = ready.modes {
                model.status.modes = Rc::new(modes);
                model.status.permission_mode = current.or_else(|| model.status.permission_mode.take());
            }
            if let Some(options) = ready.config_options {
                apply_config_options(options, model);
            }
        }
        ConversationEvent::Replay { active } => {
            if !active {
                close_stream(model);
            }
            model.replaying = active;
            if !active {
                finish_streaming(model);
                settle_tools(model, SettleScope::All, at);
                stop_turn(model);
            }
        }
        ConversationEvent::Carried { items, images } => {
            for item in items {
                if matches!(&item.content, ConversationContent::Notice { notice } if notice.kind == NoticeKind::Ended) {
                    continue;
                }
                let mut item = Rc::unwrap_or_clone(item);
                if model.index_by_id.contains_key(&item.id) {
                    item.id = format!("{}~{}", item.id, model.items.len());
                }
                item.carried = Some(true);
                for image in item.images.iter().flatten() {
                    let stored = images.as_ref().and_then(|images| images.borrow().get(&image.id).cloned());
                    if let Some(stored) = stored {
                        store_image(model, &image.id, stored);
                    }
                }
                append(item, model);
            }
            finish_streaming(model);
            settle_tools(model, SettleScope::All, at);
        }
        ConversationEvent::TurnStarted => {
            close_stream(model);
            start_turn(model, at);
        }
        ConversationEvent::LocalUser { id, text, image_count, images } => {
            close_stream(model);
            let images: Vec<ImageRef> = images
                .iter()
                .flatten()
                .map(|image| store_image(model, &image.id, StoredImage { media_type: image.media_type.clone(), data: STANDARD.encode(&image.data) }))
                .collect();
            let split = split_attachments(&text);
            append(
                ConversationItem {
                    image_count: image_count.unwrap_or(images.len() as i64),
                    images: Some(images).filter(|images| !images.is_empty()),
                    files: Some(split.files).filter(|files| !files.is_empty()),
                    snippets: Some(split.snippets).filter(|snippets| !snippets.is_empty()),
                    ..new_conversation_item(id, ConversationContent::User { text: split.text })
                },
                model,
            );
            start_turn(model, at);
            if is_compact_command(&text) {
                model.status.is_compacting = Some(true);
                model.compaction_id = Some(LOCAL_COMPACTION.to_owned());
            }
        }
        ConversationEvent::TurnEnded { stop_reason, usage, duration_ms } => end_turn(&stop_reason, usage.unwrap_or_default(), duration_ms, model, at),
        ConversationEvent::TurnFailed { message } => {
            close_stream(model);
            finish_streaming(model);
            settle_tools(model, SettleScope::Asked, at);
            stop_turn(model);
            end_compaction(model);
            if !last_item_is_error_notice(model) {
                append_notice("turn-error", NoticeKind::Error, message, model);
            }
        }
        ConversationEvent::Permission { request_id, request } => {
            if is_pending(model, &request_id) {
                return false;
            }
            close_stream(model);
            ask_permission(request_id, request, model);
        }
        ConversationEvent::Elicitation { request_id, elicitation } => {
            if is_pending(model, &request_id) {
                return false;
            }
            model.pending.push(Rc::new(new_elicitation_pending(request_id, elicitation)));
        }
        ConversationEvent::Pending { pending } => {
            if is_pending(model, pending.request_id()) {
                return false;
            }
            model.pending.push(pending);
        }
        ConversationEvent::Resolved { request_id } => {
            let Some(index) = model.pending.iter().position(|pending| pending.request_id() == request_id) else { return false };
            let resolved = model.pending.remove(index);
            if let Some(tool_id) = pending_tool_use_id(&resolved) {
                update_tool(tool_id, model, |call| {
                    if call.state == ToolCallState::AwaitingDecision {
                        call.state = ToolCallState::Running;
                    }
                });
            }
        }
        ConversationEvent::LocalNotice { notice } => {
            close_stream(model);
            append_notice("local-notice", notice.kind, notice.text, model);
        }
        ConversationEvent::LocalTool { call } => {
            close_stream(model);
            let item = new_conversation_item(call.tool_use_id.clone(), ConversationContent::Tool { call });
            append(ConversationItem { finished_at: Some(at), ..item }, model);
        }
        ConversationEvent::LocalCard { id, card } => {
            let content = ConversationContent::Card { card: Box::new(card) };
            if let Some(existing) = item_mut(model, &id) {
                Rc::make_mut(existing).content = content;
            } else {
                close_stream(model);
                append(ConversationItem { started_at: Some(at), ..new_conversation_item(id, content) }, model);
            }
        }
        ConversationEvent::Cwd { cwd } => model.status.cwd = Some(cwd),
        ConversationEvent::McpServers { servers } => {
            if model.status.mcp_servers.as_deref().map(Vec::as_slice).unwrap_or_default() == servers {
                return false;
            }
            model.status.mcp_servers = Some(Rc::new(servers));
        }
        ConversationEvent::BackgroundTask { update } => update_background(model, &update, at),
        ConversationEvent::SubagentReplay { parent_tool_use_id, updates } => replay_subagent(&parent_tool_use_id, updates, model, at),
        ConversationEvent::Queue { message } => model.queued.push(message),
        ConversationEvent::Unqueue { id } => model.queued.retain(|message| message.id != id),
        ConversationEvent::ProcessExited { code } => {
            model.status.exit_code = Some(code);
            model.status.is_starting = None;
            model.queued.clear();
            stop_turn(model);
            model.pending.clear();
            model.replaying = false;
            model.status.prompt_suggestion = None;
            end_compaction(model);
            let background = Rc::clone(&model.background);
            for task in background.iter().filter(|task| task.state == BackgroundTaskState::Running) {
                let stopped = BackgroundTaskUpdate { id: task.id.clone(), state: Some(BackgroundTaskState::Stopped), ..Default::default() };
                update_background(model, &stopped, at);
            }
            close_stream(model);
            finish_streaming(model);
            settle_tools(model, SettleScope::All, at);
            let text = if code == 0 { t!("The session has ended.") } else { t!("The session process exited with code {code}.", code = code) };
            let notice = Notice { kind: NoticeKind::Ended, text };
            append(new_conversation_item(format!("exit-{}", model.revision), ConversationContent::Notice { notice }), model);
        }
    }
    true
}

fn end_turn(stop_reason: &str, usage: TurnUsage, duration_ms: Option<i64>, model: &mut ConversationModel, at: i64) {
    let started_at = model.status.turn_started_at;
    close_stream(model);
    finish_streaming(model);
    settle_tools(model, SettleScope::Asked, at);
    background_running_commands(model, at);
    stop_turn(model);
    if model.compaction_id.as_deref() == Some(LOCAL_COMPACTION) && stop_reason == "end_turn" && !last_notice_is_compaction(model) {
        append_notice("compacted", NoticeKind::Compacted, t!("Compacted the conversation."), model);
    }
    end_compaction(model);
    match stop_reason {
        "cancelled" => note_interrupt(model),
        "refusal" => append_notice("refusal", NoticeKind::Error, t!("The model declined to respond to this request."), model),
        "max_tokens" => append_notice("max-tokens", NoticeKind::Error, t!("The reply was cut off at the output limit."), model),
        "max_turn_requests" => {
            append_notice("max-turns", NoticeKind::Error, t!("Stopped at the maximum number of requests for one turn."), model);
        }
        _ => {
            let stats = TurnStats {
                duration_ms: duration_ms.or_else(|| Some(at - started_at?)),
                input_tokens: usage.input_tokens,
                cached_read_tokens: usage.cached_read_tokens,
                output_tokens: usage.output_tokens,
            };
            if let Some(text) = turn_stats_label(&stats) {
                append_notice("turn", NoticeKind::TurnStats, text, model);
            }
        }
    }
}

fn note_interrupt(model: &mut ConversationModel) {
    if !last_notice_is_interrupt(model) {
        append_notice("interrupt", NoticeKind::Interrupted, t!("Interrupted."), model);
    }
}

fn ask_permission(request_id: String, request: PermissionRequest, model: &mut ConversationModel) {
    let tool_id = request.tool_use_id.clone();
    model.asked_tool_ids.insert(tool_id.clone());
    if !model.index_by_id.contains_key(&tool_id) {
        let call = ToolCall {
            input: request.input.clone(),
            kind: request.kind,
            title: request.title.clone(),
            diffs: request.diffs.clone(),
            ..new_tool_call(&tool_id, &request.tool_name)
        };
        append(new_conversation_item(&tool_id, ConversationContent::Tool { call: Rc::new(call) }), model);
    }
    update_tool(&tool_id, model, |call| {
        call.state = ToolCallState::AwaitingDecision;
        if call.diffs.is_none() {
            call.diffs = request.diffs.clone().filter(|diffs| !diffs.is_empty());
        }
    });
    model.pending.push(Rc::new(PendingInteraction::Permission(new_permission_pending(request_id, request))));
}

fn append_replayed_user(item: ConversationItem, model: &mut ConversationModel) {
    model.streaming_item_id = Some(item.id.clone());
    append(item, model);
}

fn new_user_id(model: &ConversationModel) -> String {
    format!("user-{}-{}", model.revision, model.items.len())
}

fn apply_update(update: SessionUpdate, model: &mut ConversationModel, now: i64) {
    match update {
        SessionUpdate::UserText { text: more, message_id } => {
            if !model.replaying {
                return;
            }
            if let Some(open) = streaming_item(model)
                && (message_id.is_none() || open.message_id.is_none() || open.message_id == message_id)
                && open.is_user()
            {
                let open = Rc::make_mut(open);
                if let ConversationContent::User { text } = &mut open.content {
                    text.push_str(&more);
                }
                open.message_id = open.message_id.take().or(message_id);
                return;
            }
            close_stream(model);
            let item = new_conversation_item(new_user_id(model), ConversationContent::User { text: more });
            append_replayed_user(ConversationItem { message_id, ..item }, model);
        }
        SessionUpdate::UserFile { path, directory } => {
            if !model.replaying {
                return;
            }
            let file = AttachedFile { path, directory };
            if let Some(open) = streaming_item(model).filter(|open| open.is_user()) {
                Rc::make_mut(open).files.get_or_insert_default().push(file);
                return;
            }
            close_stream(model);
            let item = new_conversation_item(new_user_id(model), ConversationContent::User { text: String::new() });
            append_replayed_user(ConversationItem { files: Some(vec![file]), ..item }, model);
        }
        SessionUpdate::UserImage { media_type, data } => {
            if !model.replaying {
                return;
            }
            let id = format!("image-{}-{}", model.revision, model.items.len());
            let reference = store_image(model, &id, StoredImage { media_type, data });
            if let Some(open) = streaming_item(model).filter(|open| open.is_user()) {
                let open = Rc::make_mut(open);
                open.images.get_or_insert_default().push(reference);
                open.image_count += 1;
                return;
            }
            close_stream(model);
            let item = new_conversation_item(new_user_id(model), ConversationContent::User { text: String::new() });
            append_replayed_user(ConversationItem { images: Some(vec![reference]), image_count: 1, ..item }, model);
        }
        SessionUpdate::Interrupted => {
            if model.replaying {
                close_stream(model);
                note_interrupt(model);
            }
        }
        SessionUpdate::UserRecorded { message_id } => {
            let own = model.items.iter_mut().rev().filter(|item| item.is_user() && item.parent_tool_use_id.is_none());
            if let Some(item) = own.take_while(|item| item.message_id.is_none()).last() {
                Rc::make_mut(item).message_id = Some(message_id);
            }
        }
        SessionUpdate::AgentText { text, message_id, parent_tool_use_id } => {
            append_streamed(StreamKind::Assistant, &text, message_id, parent_tool_use_id, model, now);
        }
        SessionUpdate::Thought { text, parent_tool_use_id } => append_streamed(StreamKind::Thinking, &text, None, parent_tool_use_id, model, now),
        SessionUpdate::ToolCall { update, created } => apply_tool_call(*update, created, model, now),
        SessionUpdate::Commands { commands } => model.status.commands = Rc::new(commands),
        SessionUpdate::ConversationReset { session_id } => {
            close_stream(model);
            model.status.session_id = Some(session_id);
            if !model.replaying {
                append_notice("reset", NoticeKind::Info, t!("The agent cleared its context and started a new conversation."), model);
            }
        }
        SessionUpdate::Mode { mode_id } => {
            let is_mode = |option: &SessionConfigOption| option.category.as_deref() == Some("mode") || option.id == "mode";
            for option in Rc::make_mut(&mut model.status.config_options).iter_mut().filter(|option| is_mode(option)) {
                option.current_value.clone_from(&mode_id);
            }
            model.status.permission_mode = Some(mode_id);
        }
        SessionUpdate::ConfigOptions { options } => apply_config_options(options, model),
        SessionUpdate::SessionInfo { title } => {
            if let Some(title) = title.as_deref().map(text::trim).filter(|title| !title.is_empty()) {
                model.status.session_title = Some(title.to_owned());
            }
        }
        SessionUpdate::Usage { used, size, cost, rate_limit, breakdown } => {
            let known = model.status.context_usage.take();
            model.status.context_usage = Some(breakdown.unwrap_or_else(|| ContextUsage {
                is_auto_compact_enabled: known.as_ref().is_some_and(|known| known.is_auto_compact_enabled),
                auto_compact_threshold: known.as_ref().and_then(|known| known.auto_compact_threshold),
                categories: known.map(|known| known.categories).unwrap_or_default(),
                total_tokens: used,
                max_tokens: size,
            }));
            model.status.cost = cost.or_else(|| model.status.cost.take());
            model.status.rate_limit = rate_limit.or_else(|| model.status.rate_limit.take());
        }
        SessionUpdate::Plan { entries } => {
            if model.turn_tool_ids.as_ref().is_none_or(|ids| ids.is_empty()) {
                let task = |(index, entry): (usize, crate::PlanEntry)| TaskEntry {
                    id: format!("plan-{index}"),
                    subject: entry.content,
                    active_form: None,
                    status: entry.status.into(),
                };
                model.tasks = entries.into_iter().enumerate().map(task).collect();
            }
        }
        SessionUpdate::Notice { severity, title, description } => {
            close_stream(model);
            let kind = match severity {
                NoticeSeverity::Error => NoticeKind::Error,
                NoticeSeverity::Warning => NoticeKind::Warning,
                NoticeSeverity::Info => NoticeKind::Info,
            };
            let text = description.map_or_else(|| title.clone(), |description| format!("{title} · {description}"));
            append_notice("agent-notice", kind, text, model);
        }
        SessionUpdate::Compaction { id, status, error, .. } => apply_compaction(id, status, error, model),
        SessionUpdate::Suggestions { prompts } => {
            model.status.prompt_suggestion = prompts.into_iter().next().filter(|_| !model.status.is_turn_active);
        }
        SessionUpdate::Other => {}
    }
}

fn update_background(model: &mut ConversationModel, update: &BackgroundTaskUpdate, at: i64) {
    if let Some(next) = apply_background_update(&model.background, update, at) {
        model.background = Rc::new(next);
    }
}

fn tool_task_id(tool_use_id: &str) -> String {
    format!("tool:{tool_use_id}")
}

fn background_running_commands(model: &mut ConversationModel, at: i64) {
    let mut background = Rc::clone(&model.background);
    for item in model.items.iter().rev().take_while(|item| !item.is_user()) {
        let Some(call) = item.call().filter(|_| item.parent_tool_use_id.is_none()) else { continue };
        if call.kind != Some(ToolKind::Execute) || call.state != ToolCallState::Running {
            continue;
        }
        let title = ToolPresentation::command(&call.input, call.facts.as_ref()).or_else(|| call.title.clone()).unwrap_or_else(|| call.name.clone());
        let update = BackgroundTaskUpdate {
            id: tool_task_id(&call.tool_use_id),
            title: Some(text::slice(title.split('\n').next().unwrap_or_default(), 0, 200).to_owned()),
            state: Some(BackgroundTaskState::Running),
            tool_use_id: Some(call.tool_use_id.clone()),
            ..Default::default()
        };
        if let Some(next) = apply_background_update(&background, &update, item.started_at.unwrap_or(at)) {
            background = Rc::new(next);
        }
    }
    model.background = background;
}

fn replay_subagent(parent: &str, updates: Vec<SessionUpdate>, model: &mut ConversationModel, now: i64) {
    close_stream(model);
    let before = model.items.len();
    model.items.retain(|item| item.parent_tool_use_id.as_deref() != Some(parent));
    if model.items.len() != before {
        reindex(model);
    }
    for update in updates {
        match update {
            SessionUpdate::AgentText { text, .. } => append_streamed(StreamKind::Assistant, &text, None, Some(parent.to_owned()), model, now),
            SessionUpdate::Thought { text, .. } => append_streamed(StreamKind::Thinking, &text, None, Some(parent.to_owned()), model, now),
            SessionUpdate::ToolCall { mut update, .. }
                if item_by_id(model, &update.tool_call_id).is_none_or(|item| item.parent_tool_use_id.as_deref() == Some(parent)) =>
            {
                update.parent_tool_use_id = Some(parent.to_owned());
                apply_tool_call(*update, true, model, now);
            }
            _ => {}
        }
    }
    close_stream(model);
}

fn apply_compaction(id: String, status: CompactionStatus, error: Option<String>, model: &mut ConversationModel) {
    match status {
        CompactionStatus::InProgress => {
            model.status.is_compacting = Some(true);
            model.compaction_id = Some(id);
        }
        CompactionStatus::Completed => {
            close_stream(model);
            end_compaction(model);
            if !last_notice_is_compaction(model) {
                append_notice("compacted", NoticeKind::Compacted, t!("Compacted the conversation."), model);
            }
        }
        CompactionStatus::Failed => {
            close_stream(model);
            end_compaction(model);
            let text = match error {
                None => t!("Couldn't compact the conversation."),
                Some(error) => t!("Couldn't compact the conversation · {error}", error = error),
            };
            append_notice("compact-failed", NoticeKind::Error, text, model);
        }
        CompactionStatus::Cancelled => end_compaction(model),
    }
}

fn last_notice_is_compaction(model: &ConversationModel) -> bool {
    let compacted = |item: &Rc<ConversationItem>| matches!(&item.content, ConversationContent::Notice { notice } if notice.kind == NoticeKind::Compacted);
    model.items.iter().rev().take_while(|item| !item.is_user()).any(compacted)
}

fn end_compaction(model: &mut ConversationModel) {
    model.status.is_compacting = None;
    model.compaction_id = None;
}

fn apply_config_options(options: Vec<SessionConfigOption>, model: &mut ConversationModel) {
    let current = |category: &str| config_by_category(Some(&options), category).map(|option| option.current_value.clone());
    let status = &mut model.status;
    status.model = current("model").or_else(|| status.model.take());
    status.effort = current("thought_level");
    status.permission_mode = current("mode").or_else(|| status.permission_mode.take());
    status.config_options = Rc::new(options);
}

fn item_mut<'a>(model: &'a mut ConversationModel, id: &str) -> Option<&'a mut Rc<ConversationItem>> {
    let index = *model.index_by_id.get(id)?;
    model.items.get_mut(index)
}

fn streaming_item(model: &mut ConversationModel) -> Option<&mut Rc<ConversationItem>> {
    let index = *model.index_by_id.get(model.streaming_item_id.as_ref()?)?;
    model.items.get_mut(index)
}

fn close_stream(model: &mut ConversationModel) {
    let replaying = model.replaying;
    if let Some(open) = streaming_item(model) {
        match &open.content {
            ConversationContent::Assistant { is_streaming: true, .. } | ConversationContent::Thinking { is_streaming: true, .. } => {
                stop_streaming(Rc::make_mut(open));
            }
            ConversationContent::User { text } if replaying => {
                let text = text.clone();
                let open = Rc::clone(open);
                settle_replayed_user(model, open, &text);
            }
            _ => {}
        }
    }
    forget_stream(model);
}

fn replayed_user(mut item: Rc<ConversationItem>, own: &str) -> Rc<ConversationItem> {
    let display = auto_continuation_display(own)
        .or_else(|| peer_prompt_display(own))
        .or_else(|| worker_prompt_display(own))
        .or_else(|| stop_background_prompt_display(own));
    if let Some(text) = display {
        Rc::make_mut(&mut item).content = ConversationContent::User { text };
        return item;
    }
    let split = split_attachments(own);
    let attached = !split.files.is_empty() || !split.snippets.is_empty();
    let text = if attached { split.text } else { own.to_owned() };
    if !attached && matches!(&item.content, ConversationContent::User { text: shown } if *shown == text) {
        return item;
    }
    let changed = Rc::make_mut(&mut item);
    changed.content = ConversationContent::User { text };
    if !split.files.is_empty() {
        changed.files.get_or_insert_default().extend(split.files);
    }
    if !split.snippets.is_empty() {
        changed.snippets.get_or_insert_default().extend(split.snippets);
    }
    item
}

fn replayed_shell(id: String, record: &ShellRecord, at: Option<i64>) -> ConversationItem {
    let output: Vec<&str> = [record.stdout.as_str(), record.stderr.as_str()].into_iter().filter(|part| !part.is_empty()).collect();
    let call = ToolCall {
        kind: Some(ToolKind::Execute),
        input: json!({ "command": record.command }),
        state: ToolCallState::Succeeded,
        result: Some(output.join("\n")),
        ..new_tool_call(&id, USER_SHELL_TOOL)
    };
    ConversationItem { started_at: at, finished_at: at, ..new_conversation_item(id, ConversationContent::Tool { call: Rc::new(call) }) }
}

fn is_blank_user(item: &ConversationItem) -> bool {
    matches!(&item.content, ConversationContent::User { text } if text::trim(text).is_empty())
        && item.image_count == 0
        && item.files.as_ref().is_none_or(Vec::is_empty)
        && item.snippets.as_ref().is_none_or(Vec::is_empty)
}

fn settle_replayed_user(model: &mut ConversationModel, open: Rc<ConversationItem>, text: &str) {
    let Some(index) = model.index_by_id.get(&open.id).copied() else { return };
    let context = split_turn_context(text);
    let shells: Vec<Rc<ConversationItem>> = context
        .shells
        .iter()
        .enumerate()
        .map(|(order, record)| Rc::new(replayed_shell(format!("shell-{}-{order}", open.id), record, open.started_at)))
        .collect();
    let item = replayed_user(open, &context.text);
    if shells.is_empty() && !is_blank_user(&item) {
        model.items[index] = item;
        return;
    }
    let own = Some(item).filter(|item| !is_blank_user(item));
    model.items.splice(index..=index, shells.into_iter().chain(own));
    reindex(model);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StreamKind {
    Assistant,
    Thinking,
}

fn append_streamed(kind: StreamKind, more: &str, message_id: Option<String>, parent_tool_use_id: Option<String>, model: &mut ConversationModel, now: i64) {
    let same_message = message_id.is_none() || model.streaming_message_id.is_none() || message_id == model.streaming_message_id;
    if same_message
        && let Some(open) = streaming_item(model)
        && open.parent_tool_use_id == parent_tool_use_id
        && matches!(
            (kind, &open.content),
            (StreamKind::Assistant, ConversationContent::Assistant { .. }) | (StreamKind::Thinking, ConversationContent::Thinking { .. })
        )
    {
        if let ConversationContent::Assistant { text, is_streaming } | ConversationContent::Thinking { text, is_streaming } = &mut Rc::make_mut(open).content {
            text.push_str(more);
            *is_streaming = true;
        }
        model.streaming_message_id = message_id.or_else(|| model.streaming_message_id.take());
        return;
    }
    close_stream(model);
    let main_thread = parent_tool_use_id.is_none();
    if kind == StreamKind::Assistant && main_thread && !model.replaying {
        background_running_commands(model, now);
    }
    let text = more.to_owned();
    let (prefix, content) = match kind {
        StreamKind::Assistant => ("assistant", ConversationContent::Assistant { text, is_streaming: true }),
        StreamKind::Thinking => ("thinking", ConversationContent::Thinking { text, is_streaming: true }),
    };
    let id = format!("{prefix}-{}-{}", model.revision, model.items.len());
    let item = ConversationItem {
        message_id: message_id.clone().filter(|_| kind == StreamKind::Assistant && main_thread),
        parent_tool_use_id: parent_tool_use_id.clone(),
        ..new_conversation_item(id.clone(), content)
    };
    append(item, model);
    model.streaming_item_id = Some(id);
    model.streaming_message_id = message_id;
    model.streaming_parent_id = parent_tool_use_id;
}

fn tool_state(status: Option<ToolStatus>, previous: Option<ToolCallState>) -> ToolCallState {
    match status {
        Some(ToolStatus::Completed) => ToolCallState::Succeeded,
        Some(ToolStatus::Failed) => ToolCallState::Failed,
        Some(ToolStatus::InProgress) => previous.filter(|state| *state == ToolCallState::AwaitingDecision).unwrap_or(ToolCallState::Running),
        Some(ToolStatus::Pending) | None => previous.unwrap_or(ToolCallState::Running),
    }
}

const DEEPEST_VALUE: usize = 100;

fn is_deeper(value: &Value, left: usize) -> bool {
    let is_over = |inner: &Value| left == 0 || is_deeper(inner, left - 1);
    match value {
        Value::Array(items) => items.iter().any(is_over),
        Value::Object(entries) => entries.values().any(is_over),
        _ => false,
    }
}

fn result_text(text: Option<String>, raw_output: Option<&Value>) -> Option<String> {
    text.or_else(|| jstring(raw_output)).or_else(|| jstr(jget(raw_output, &["output"])).map(str::to_owned))
}

fn merged_launch(previous: Option<SubagentLaunch>, next: SubagentLaunch) -> SubagentLaunch {
    let previous = previous.unwrap_or_default();
    SubagentLaunch {
        kind: next.kind.or(previous.kind),
        task: next.task.or(previous.task),
        prompt: next.prompt.or(previous.prompt),
        model: next.model.or(previous.model),
    }
}

fn is_finished(state: ToolCallState) -> bool {
    matches!(state, ToolCallState::Succeeded | ToolCallState::Failed)
}

fn apply_tool_call(update: ToolCallUpdate, created: bool, model: &mut ConversationModel, now: i64) {
    let ToolCallUpdate {
        tool_call_id: id,
        name,
        title,
        kind,
        status,
        raw_input,
        facts,
        raw_output,
        text,
        images,
        diffs,
        locations,
        progress,
        subagent,
        parent_tool_use_id,
    } = update;
    let raw_input = raw_input.map(|input| if is_deeper(&input, DEEPEST_VALUE) { json!({ "arguments": json::stringify(&input) }) } else { input });
    let raw_output = raw_output.map(|output| if is_deeper(&output, DEEPEST_VALUE) { Value::String(json::stringify(&output)) } else { output });
    let known = item_by_id(model, &id).is_some_and(|item| item.call().is_some());
    if !known && !created && !model.replaying && name.is_none() && title.is_none() {
        return;
    }
    let result = result_text(text, raw_output.as_ref());
    if !known {
        close_stream(model);
    }
    let images: Vec<ImageRef> = images
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(index, image)| store_image(model, &format!("{id}:image:{index}"), StoredImage { media_type: image.media_type, data: image.data }))
        .collect();
    let result_images = Some(images).filter(|images| !images.is_empty());

    if !known {
        let state = tool_state(status, None);
        let call = ToolCall {
            tool_use_id: id.clone(),
            name: name.or_else(|| title.clone()).unwrap_or_else(|| t!("Tool")),
            kind,
            title,
            input: raw_input.filter(|input| !input.is_null()).unwrap_or_else(|| Value::Object(Map::new())),
            facts,
            partial_input: String::new(),
            result,
            result_meta: raw_output,
            result_images,
            diffs,
            locations,
            progress: None,
            subagent,
            state,
        };
        let turn_call = Rc::new(call);
        let item = ConversationItem {
            finished_at: is_finished(state).then_some(now),
            parent_tool_use_id,
            ..new_conversation_item(id, ConversationContent::Tool { call: Rc::clone(&turn_call) })
        };
        append(item, model);
        apply_turn_tool(&turn_call, model);
        return;
    }

    let Some(item) = item_mut(model, &id).map(Rc::make_mut) else { return };
    let ConversationContent::Tool { call: shared } = &mut item.content else { return };
    let call = Rc::make_mut(shared);
    let state = tool_state(status, Some(call.state));
    if let Some(name) = name.filter(|_| call.title.as_ref().is_none_or(|title| *title == call.name)) {
        call.name = name;
    }
    call.kind = kind.or(call.kind);
    if title.is_some() {
        call.title = title;
    }
    if diffs.is_some() {
        call.diffs = diffs;
    }
    if locations.is_some() {
        call.locations = locations;
    }
    if raw_output.is_some() {
        call.result_meta = raw_output;
    }
    if progress.is_some() {
        call.progress = progress;
    }
    if let Some(launch) = subagent {
        call.subagent = Some(merged_launch(call.subagent.take(), launch));
    }
    if result.is_some() {
        call.result = result;
    }
    if result_images.is_some() {
        call.result_images = result_images;
    }
    call.partial_input.clear();
    if let Some(input) = raw_input {
        if state == ToolCallState::Running && status == Some(ToolStatus::Pending) {
            call.partial_input = json::stringify(&input);
        }
        call.facts = facts;
        if !input.is_null() {
            call.input = input;
        }
    }
    call.state = state;
    let turn_call = Rc::clone(shared);
    if is_finished(state) {
        item.finished_at = item.finished_at.or(Some(now));
        let result = turn_call.result.as_deref().map(text::trim).filter(|result| !result.is_empty());
        let finished = BackgroundTaskUpdate {
            id: tool_task_id(&id),
            state: Some(if state == ToolCallState::Failed { BackgroundTaskState::Failed } else { BackgroundTaskState::Completed }),
            summary: result.and_then(|result| result.rsplit('\n').next()).map(|line| text::slice(line, 0, 200).to_owned()),
            ..Default::default()
        };
        update_background(model, &finished, now);
    }
    apply_turn_tool(&turn_call, model);
}

fn apply_turn_tool(call: &ToolCall, model: &mut ConversationModel) {
    let plans = call.name == UPDATE_PLAN_FULL_NAME;
    if !(plans || call.name == WRAP_UP_FULL_NAME) || call.state != ToolCallState::Succeeded {
        return;
    }
    if !model.turn_tool_ids.get_or_insert_default().insert(call.tool_use_id.clone()) {
        return;
    }
    if plans {
        apply_plan_update(&mut model.tasks, &call.input).ok();
    } else {
        complete_plan(&mut model.tasks);
    }
}

fn settle_tools(model: &mut ConversationModel, scope: SettleScope, at: i64) {
    let waiting: HashSet<&str> = model.pending.iter().filter_map(|pending| pending_tool_use_id(pending)).collect();
    for item in &mut model.items {
        let Some(call) = item.call() else { continue };
        let settles = match scope {
            SettleScope::All => !is_finished(call.state),
            SettleScope::Asked => call.state == ToolCallState::AwaitingDecision && !waiting.contains(call.tool_use_id.as_str()),
        };
        if settles {
            let item = Rc::make_mut(item);
            fail_call(item);
            item.finished_at = item.finished_at.or(Some(at));
        }
    }
}
