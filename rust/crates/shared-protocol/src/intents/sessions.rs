use std::rc::Rc;

use base64::Engine;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use base64::prelude::BASE64_STANDARD;
use jskit::num;
use serde_json::Value;
use shared_session::{
    AgentKind, AttachedSnippet, CardSection, ConversationItem, DiffLine, ElicitationAction, LEGACY_AGENT_KIND, NativeCommand, NoticeKind, PreviewServerState,
    RewindPoint, RewindPreview, RewindScope, SESSION_CARDS, SESSION_GROUPINGS, SESSION_SORTS, SESSION_STATUS_FILTERS, SessionHistoryEntry, SessionPanelName,
    SessionSearchResult,
};
use zodlite::{Schema, array, boolean, discriminated, enumeration, literal, number, object, record, shape, string, union};

use super::{by_id, none};
use crate::protocol::*;
use crate::wire::{IDArgs, NoArgs};

fn base64_text(bytes: &[u8]) -> Value {
    BASE64_STANDARD.encode(bytes).into()
}

fn byte(value: &Value) -> u8 {
    value.as_f64().unwrap_or_default() as u8
}

fn text_bytes(text: Value) -> Value {
    const LOOSE: GeneralPurpose = GeneralPurpose::new(
        &alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true).with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    let written = text.as_str().unwrap_or_default();
    if BASE64_STANDARD.decode(written).is_ok() {
        return text;
    }
    let mut kept: String = written
        .encode_utf16()
        .map(|unit| match char::from(unit as u8) {
            '-' => '+',
            '_' => '/',
            each => each,
        })
        .take_while(|&each| each != '=')
        .filter(|each| each.is_ascii_alphanumeric() || matches!(each, '+' | '/'))
        .collect();
    if kept.len() % 4 == 1 {
        kept.pop();
    }
    base64_text(&LOOSE.decode(kept).unwrap_or_default())
}

fn listed_bytes(list: Value) -> Value {
    base64_text(&list.as_array().into_iter().flatten().map(byte).collect::<Vec<_>>())
}

fn indexed_bytes(record: Value) -> Value {
    let Value::Object(record) = record else { return record };
    let mut out = vec![0; record.len()];
    for (key, value) in &record {
        let index = num::parse(key);
        if index.fract() == 0.0 && index >= 0.0 && index < out.len() as f64 {
            out[index as usize] = byte(value);
        }
    }
    base64_text(&out)
}

fn image() -> Schema {
    let byte = || number().int().min(0).max(255);
    let bytes = union([string().transform(text_bytes), array(byte()).transform(listed_bytes), record(byte()).transform(indexed_bytes)]);
    object(shape! { "id": string(), "mediaType": string(), "data": bytes })
}

fn snippet() -> Schema {
    object(shape! { "label": string().optional(), "text": string() })
}

fn permission_answer() -> Schema {
    discriminated(
        "kind",
        [
            object(shape! { "kind": literal("allow") }),
            object(shape! { "kind": literal("deny"), "feedback": string().optional() }),
            object(shape! { "kind": literal("option"), "optionId": string() }),
        ],
    )
}

fn answer() -> Schema {
    object(shape! { "action": enumeration(ElicitationAction::ALL), "values": record(union([string(), boolean()])).optional() })
}

fn notice() -> Schema {
    object(shape! { "kind": enumeration(NoticeKind::ALL), "text": string() })
}

fn history_entry() -> Schema {
    object(shape! {
        "sessionID": string().min(1), "title": string().default(""), "cwd": string().default(""),
        "agent": enumeration(AgentKind::ALL).default(LEGACY_AGENT_KIND.as_str()), "updatedAt": string().optional(),
    })
}

fn composer_carry() -> Schema {
    object(shape! {
        "draft": string(),
        "files": array(object(shape! { "path": string(), "directory": boolean() })).optional(),
        "snippets": array(snippet()).optional(),
        "pastes": record(string()).optional(),
    })
}

fn list_view() -> Schema {
    object(shape! {
        "groupBy": enumeration(SESSION_GROUPINGS).optional(), "sortBy": enumeration(SESSION_SORTS).optional(),
        "status": enumeration(SESSION_STATUS_FILTERS).optional(),
    })
}

intents! {
    "sessions.open" => SessionsOpen(SessionsOpenArgs) -> SessionOpened = object(shape! { "directory": string(), "worktree": boolean().optional() });
    "sessions.close" => SessionsClose(SessionsCloseArgs) -> SessionCloseReply = object(shape! { "id": string(), "discardWorktree": boolean().optional() });
    "sessions.viewing" => SessionsViewing(SessionsViewingArgs) -> () = object(shape! { "viewer": string(), "sessionID": string().optional() });
    "sessions.focus" => SessionsFocus(SessionsFocusArgs) -> () = object(shape! { "focused": boolean() });
    "session.submit" => SessionSubmit(SessionSubmitArgs) -> Option<NativeCommand> = object(shape! {
        "id": string(),
        "text": string(),
        "images": array(image()),
        "now": boolean().optional(),
        "display": string().optional(),
        "pastes": record(string()).optional(),
        "files": array(string()).optional(),
        "snippets": array(snippet()).optional(),
    });
    "session.send" => SessionSend(SessionSendArgs) -> () = object(shape! { "id": string(), "text": string(), "images": array(image()) });
    "session.addDirectory" => SessionAddDirectory(SessionAddDirectoryArgs) -> () = object(shape! { "id": string(), "path": string() });
    "session.mcpApproval" => SessionMcpApproval(SessionMcpApprovalArgs) -> () = object(shape! {
        "id": string(),
        "requestID": string(),
        "choice": enumeration(McpApprovalChoice::ALL),
    });
    "session.interrupt" => SessionInterrupt(IDArgs) -> () = by_id();
    "session.externalEditor" => SessionExternalEditor(SessionExternalEditorArgs) -> () = object(shape! { "id": string(), "text": string() });
    "session.respond" => SessionRespond(SessionRespondArgs) -> () = object(shape! { "id": string(), "requestID": string(), "answer": permission_answer() });
    "session.answer" => SessionAnswer(SessionAnswerArgs) -> () = object(shape! { "id": string(), "requestID": string(), "answer": answer() });
    "session.setModel" => SessionSetModel(SessionSetModelArgs) -> () = object(shape! {
        "id": string(),
        "value": string(),
        "carry": composer_carry().optional(),
    });
    "session.setOption" => SessionSetOption(SessionSetOptionArgs) -> () = object(shape! { "id": string(), "configID": string(), "value": string() });
    "session.setEffort" => SessionSetEffort(SessionSetEffortArgs) -> () = object(shape! { "id": string(), "value": string() });
    "session.setPermissionMode" => SessionSetPermissionMode(SessionSetPermissionModeArgs) -> () = object(shape! { "id": string(), "value": string() });
    "session.rename" => SessionRename(SessionRenameArgs) -> () = object(shape! { "id": string(), "title": string() });
    "session.sendQueuedNow" => SessionSendQueuedNow(SessionSendQueuedNowArgs) -> () = object(shape! { "id": string(), "messageID": string() });
    "session.editQueued" => SessionEditQueued(SessionEditQueuedArgs) -> Option<WireQueuedMessage> = object(shape! { "id": string(), "messageID": string() });
    "session.dropQueued" => SessionDropQueued(SessionDropQueuedArgs) -> () = object(shape! { "id": string(), "messageID": string() });
    "session.addNotice" => SessionAddNotice(SessionAddNoticeArgs) -> () = object(shape! { "id": string(), "notice": notice() });
    "session.history" => SessionHistory(IDArgs) -> Vec<SessionHistoryEntry> = by_id();
    "session.resume" => SessionResume(SessionResumeArgs) -> () = object(shape! { "id": string(), "entry": history_entry() });
    "session.fork" => SessionFork(SessionForkArgs) -> () = object(shape! { "id": string(), "beforeItemID": string().optional() });
    "session.rewindPoints" => SessionRewindPoints(IDArgs) -> Vec<RewindPoint> = by_id();
    "session.rewindPreview" => SessionRewindPreview(SessionRewindPreviewArgs) -> RewindPreview = object(shape! { "id": string(), "itemID": string() });
    "session.rewind" => SessionRewind(SessionRewindArgs) -> () = object(shape! { "id": string(), "itemID": string(), "scope": enumeration(RewindScope::ALL) });
    "session.card" => SessionCard(SessionCardArgs) -> () = object(shape! { "id": string(), "card": enumeration(SESSION_CARDS) });
    "session.planMeters" => SessionPlanMeters(IDArgs) -> Option<CardSection> = by_id();
    "session.panel" => SessionPanel(SessionPanelArgs) -> shared_session::SessionPanel = object(shape! {
        "id": string(),
        "panel": enumeration(SessionPanelName::ALL),
        "row": string().optional(),
        "argument": string().optional(),
    });
    "session.panelAction" => SessionPanelAction(SessionPanelActionArgs) -> shared_session::SessionPanelResult = object(shape! {
        "id": string(),
        "panel": enumeration(SessionPanelName::ALL),
        "rowID": string(),
    });
    "session.stopBackground" => SessionStopBackground(SessionStopBackgroundArgs) -> () = object(shape! { "id": string(), "taskID": string() });
    "session.backgroundOutput" => SessionBackgroundOutput(SessionBackgroundOutputArgs) -> SessionBackgroundOutputReply = object(shape! {
        "id": string(),
        "taskID": string(),
    });
    "session.subagentTranscript" => SessionSubagentTranscript(SessionSubagentTranscriptArgs) -> Vec<Rc<ConversationItem>> = object(shape! {
        "id": string(),
        "toolUseID": string(),
    });
    "session.files" => SessionFiles(SessionFilesArgs) -> Vec<String> = object(shape! { "id": string(), "query": string() });
    "session.aside" => SessionAside(SessionAsideArgs) -> () = object(shape! { "id": string(), "question": string() });
    "session.aside.clear" => SessionAsideClear(IDArgs) -> () = by_id();
    "session.peers" => SessionPeers(SessionPeersArgs) -> Vec<SessionMentionCandidate> = object(shape! { "id": string(), "query": string() });
    "session.peerSnippet" => SessionPeerSnippet(SessionPeerSnippetArgs) -> AttachedSnippet = object(shape! { "id": string(), "peerID": string() });
    "session.promptHistory" => SessionPromptHistory(SessionPromptHistoryArgs) -> Vec<PromptHistoryItem> = object(shape! {
        "id": string(),
        "scope": enumeration(PromptHistoryScope::ALL).optional(),
    });
    "session.items" => SessionItems(IDArgs) -> SessionItemsSnapshot = by_id();
    "session.image" => SessionImage(SessionImageArgs) -> Option<WireImage> = object(shape! { "id": string(), "imageID": string() });
    "session.preview.start" => SessionPreviewStart(SessionPreviewStartArgs) -> PreviewServerState = object(shape! {
        "id": string(),
        "name": string().optional(),
    });
    "session.preview.stop" => SessionPreviewStop(SessionPreviewStopArgs) -> () = object(shape! { "id": string(), "name": string().optional() });
    "session.changes.watch" => SessionChangesWatch(SessionChangesWatchArgs) -> () = object(shape! { "id": string(), "viewer": string(), "on": boolean() });
    "session.fileDiff" => SessionFileDiff(SessionFileDiffArgs) -> Option<Vec<DiffLine>> = object(shape! { "id": string(), "path": string() });
    "session.file" => SessionFile(SessionFileArgs) -> shared_session::SessionFile = object(shape! { "id": string(), "path": string() });
    "session.fileTree" => SessionFileTree(IDArgs) -> shared_session::SessionFileTree = by_id();
    "session.file.save" => SessionFileSave(SessionFileSaveArgs) -> shared_session::SessionFileSaveReply = object(shape! {
        "id": string(),
        "path": string(),
        "content": string(),
        "baseStamp": string().optional(),
        "force": boolean().optional(),
    });
    "session.changes.scope" => SessionChangesScope(SessionChangesScopeArgs) -> () = object(shape! { "id": string(), "scope": string() });
    "session.gitAction" => SessionGitAction(SessionGitActionArgs) -> () = object(shape! { "id": string(), "action": enumeration(SessionGitActionKind::ALL) });
    "session.review.add" => SessionReviewAdd(SessionReviewAddArgs) -> () = object(shape! {
        "id": string(),
        "path": string(),
        "line": number().int().optional(),
        "side": enumeration(ReviewSide::ALL).optional(),
        "lineText": string(),
        "text": string(),
    });
    "session.review.edit" => SessionReviewEdit(SessionReviewEditArgs) -> () = object(shape! { "id": string(), "commentID": string(), "text": string() });
    "session.review.remove" => SessionReviewRemove(SessionReviewRemoveArgs) -> () = object(shape! { "id": string(), "commentID": string() });
    "session.review.submit" => SessionReviewSubmit(IDArgs) -> () = by_id();
    "session.review.draft" => SessionReviewDraft(IDArgs) -> () = by_id();
    "sessions.archive" => SessionsArchive(SessionsArchiveArgs) -> SessionCloseReply = object(shape! {
        "id": string().optional(),
        "sessionID": string().optional(),
        "discardWorktree": boolean().optional(),
    });
    "sessions.archiveGroup" => SessionsArchiveGroup(SessionsArchiveGroupArgs) -> SessionsArchiveGroupReply = object(shape! { "groupKey": string() });
    "sessions.markUnread" => SessionsMarkUnread(IDArgs) -> () = by_id();
    "sessions.pin" => SessionsPin(SessionsPinArgs) -> () = object(shape! { "sessionID": string(), "pinned": boolean() });
    "sessions.list.view" => SessionsListView(SessionsListViewArgs) -> () = object(shape! { "view": list_view().optional(), "reset": boolean().optional() });
    "sessions.worktrees" => SessionsWorktrees(NoArgs) -> SessionWorktreeList = none();
    "sessions.worktree.remove" => SessionsWorktreeRemove(SessionsWorktreeRemoveArgs) -> SessionCloseReply = object(shape! {
        "path": string(),
        "discard": boolean().optional(),
    });
    "sessions.worktrees.cleanup" => SessionsWorktreesCleanup(SessionsWorktreesCleanupArgs) -> SessionsWorktreesCleanupReply = object(shape! {
        "includeDirty": boolean(),
    });
    "sessions.spawnTask" => SessionsSpawnTask(SessionsSpawnTaskArgs) -> SessionOpened = object(shape! {
        "taskID": string(),
        "title": string(),
        "prompt": string(),
        "cwd": string().optional(),
    });
    "sessions.unarchive" => SessionsUnarchive(SessionsUnarchiveArgs) -> () = object(shape! { "sessionID": string() });
    "sessions.dormant.dismiss" => SessionsDormantDismiss(SessionsDormantDismissArgs) -> SessionCloseReply = object(shape! {
        "sessionID": string(),
        "discardWorktree": boolean().optional(),
    });
    "sessions.search" => SessionsSearch(SessionsSearchArgs) -> SessionSearchResult = object(shape! { "query": string(), "directory": string().optional() });
    "sessions.continue" => SessionsContinue(SessionsContinueArgs) -> SessionOpened = object(shape! { "directory": string() });
    "sessions.resumePast" => SessionsResumePast(SessionsResumePastArgs) -> SessionOpened = object(shape! {
        "sessionID": string(),
        "cwd": string(),
        "title": string().optional(),
        "agent": enumeration(AgentKind::ALL).optional(),
    });
    "sessions.transcript" => SessionsTranscript(SessionsTranscriptArgs) -> SessionTranscript = object(shape! {
        "sessionID": string(),
        "cwd": string(),
        "agent": enumeration(AgentKind::ALL).optional(),
    });
    "sessions.registry.watch" => SessionsRegistryWatch(SessionsRegistryWatchArgs) -> () = object(shape! {
        "viewer": enumeration(RegistryViewer::ALL),
        "on": boolean(),
    });
    "sessions.registry.handoff" => SessionsRegistryHandoff(SessionsRegistryHandoffArgs) -> SessionOpened = object(shape! { "key": string() });
    "sessions.registry.close" => SessionsRegistryClose(SessionsRegistryCloseArgs) -> () = object(shape! { "key": string() });
    "sessions.registry.dismissError" => SessionsRegistryDismissError(NoArgs) -> () = none();
}
