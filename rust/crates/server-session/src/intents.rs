use std::rc::Rc;

use agent_drivers::ImageAttachment;
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use jskit::{Result, bail, rt};
use server_host::AppHost;
use shared_base::t;
use shared_protocol::{ComposerCarry, ComposerInjection, PromptHistoryScope, SessionBackgroundOutputReply, WireImage, intents};
use shared_session::{COMMIT_PROMPT, ChangesScope, PreviewServerStatus, ReviewComment, review_message};

use crate::changes::SaveFileOptions;
use crate::engine::SessionEngine;
use crate::live_session::SubmitOptions;

fn attachments(images: Vec<WireImage>) -> Vec<ImageAttachment> {
    let attachment =
        |image: WireImage| ImageAttachment { id: image.id, media_type: image.media_type, data: BASE64_STANDARD.decode(image.data).unwrap_or_default() };
    images.into_iter().map(attachment).collect()
}

fn carried(carry: ComposerCarry) -> ComposerInjection {
    ComposerInjection { draft: carry.draft, files: carry.files, snippets: carry.snippets, pastes: carry.pastes, ..ComposerInjection::default() }
}

pub fn register_session_intents(host: &Rc<AppHost>, engine: &Rc<SessionEngine>) -> Result<()> {
    register_views(host, engine)?;
    register_conversation(host, engine)?;
    register_history(host, engine)?;
    register_panels(host, engine)?;
    register_changes(host, engine)
}

fn register_views(host: &Rc<AppHost>, engine: &Rc<SessionEngine>) -> Result<()> {
    let me = engine.clone();
    host.handle::<intents::SessionsViewing>(async move |args| {
        me.attention.view(&args.viewer, args.session_id.as_deref());
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionPreviewStart>(async move |args| {
        let server = me.previews.start(&args.id, args.name.as_deref()).await?;
        if server.status == PreviewServerStatus::Running
            && let Some(url) = &server.url
        {
            me.previews.open(&args.id, url);
        }
        Ok(server)
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionPreviewStop>(async move |args| me.previews.stop(&args.id, args.name.as_deref()).map(drop))?;
    let me = engine.clone();
    host.handle::<intents::SessionsFocus>(async move |args| {
        me.attention.focus(args.focused);
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionsClose>(async move |args| me.close(&args.id, args.discard_worktree == Some(true)).await)
}

fn register_conversation(host: &Rc<AppHost>, engine: &Rc<SessionEngine>) -> Result<()> {
    let me = engine.clone();
    host.handle::<intents::SessionSubmit>(async move |args| {
        let options = SubmitOptions {
            now: args.now == Some(true),
            display: args.display,
            pastes: args.pastes,
            files: args.files.unwrap_or_default(),
            snippets: args.snippets.unwrap_or_default(),
        };
        Ok(me.need(&args.id)?.submit(&args.text, attachments(args.images), options))
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionSend>(async move |args| {
        me.need(&args.id)?.send(&args.text, attachments(args.images));
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionAddDirectory>(async move |args| {
        me.need(&args.id)?.add_directory(&args.path);
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionMcpApproval>(async move |args| me.need(&args.id)?.resolve_mcp_approval(&args.request_id, args.choice))?;
    let me = engine.clone();
    host.handle::<intents::SessionInterrupt>(async move |args| {
        me.need(&args.id)?.interrupt();
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionExternalEditor>(async move |args| me.need(&args.id)?.edit_externally(&args.text).await)?;
    let me = engine.clone();
    host.handle::<intents::SessionRespond>(async move |args| {
        me.need(&args.id)?.respond(&args.request_id, args.answer);
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionAnswer>(async move |args| me.need(&args.id)?.answer(&args.request_id, args.answer))?;
    let me = engine.clone();
    host.handle::<intents::SessionSetModel>(async move |args| {
        me.need(&args.id)?.set_model(&args.value, args.carry.map(carried));
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionSetOption>(async move |args| {
        me.need(&args.id)?.set_option(&args.config_id, &args.value);
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionSetEffort>(async move |args| {
        me.need(&args.id)?.set_effort(&args.value);
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionSetPermissionMode>(async move |args| {
        me.need(&args.id)?.set_permission_mode(&args.value);
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionRename>(async move |args| {
        me.need(&args.id)?.rename(Some(&args.title));
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionSendQueuedNow>(async move |args| {
        me.need(&args.id)?.controller.send_queued_now(&args.message_id);
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionEditQueued>(async move |args| Ok(me.need(&args.id)?.edit_queued(&args.message_id)))?;
    let me = engine.clone();
    host.handle::<intents::SessionDropQueued>(async move |args| {
        me.need(&args.id)?.controller.take_queued(&args.message_id);
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionAddNotice>(async move |args| {
        me.need(&args.id)?.add_notice(args.notice);
        Ok(())
    })
}

fn register_history(host: &Rc<AppHost>, engine: &Rc<SessionEngine>) -> Result<()> {
    let me = engine.clone();
    host.handle::<intents::SessionHistory>(async move |args| me.resumable_history(&args.id).await)?;
    let me = engine.clone();
    host.handle::<intents::SessionResume>(async move |args| {
        me.need(&args.id)?.request_resume(args.entry);
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionFork>(async move |args| {
        me.need(&args.id)?.fork(args.before_item_id.as_deref());
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionRewindPoints>(async move |args| me.rewind_points(&args.id).await)?;
    let me = engine.clone();
    host.handle::<intents::SessionRewindPreview>(async move |args| me.rewind_preview(&args.id, &args.item_id).await)?;
    let me = engine.clone();
    host.handle::<intents::SessionRewind>(async move |args| me.rewind(&args.id, &args.item_id, args.scope).await)
}

fn register_panels(host: &Rc<AppHost>, engine: &Rc<SessionEngine>) -> Result<()> {
    let me = engine.clone();
    host.handle::<intents::SessionCard>(async move |args| {
        rt::spawn(me.show_card(&me.need(&args.id)?, args.card, &format!("/{}", args.card)));
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionPlanMeters>(async move |args| me.plan_meters(&args.id).await)?;
    let me = engine.clone();
    host.handle::<intents::SessionPanel>(async move |args| me.panel(&args.id, args.panel, args.row.as_deref(), args.argument.as_deref()).await)?;
    let me = engine.clone();
    host.handle::<intents::SessionPanelAction>(async move |args| me.panel_action(&args.id, args.panel, &args.row_id).await)?;
    let me = engine.clone();
    host.handle::<intents::SessionStopBackground>(async move |args| {
        me.need(&args.id)?.stop_background(&args.task_id);
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionBackgroundOutput>(async move |args| {
        let output = me.need(&args.id)?.background_output(&args.task_id).await;
        Ok(SessionBackgroundOutputReply { text: output.text, truncated: output.truncated.then_some(true) })
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionSubagentTranscript>(async move |args| Ok(me.need(&args.id)?.subagent_items(&args.tool_use_id).await))?;
    let me = engine.clone();
    host.handle::<intents::SessionFiles>(async move |args| me.file_candidates(&args.id, &args.query).await)?;
    let me = engine.clone();
    host.handle::<intents::SessionAside>(async move |args| {
        rt::spawn(me.need(&args.id)?.ask_aside(&args.question));
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionAsideClear>(async move |args| {
        me.need(&args.id)?.clear_asides();
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionPeers>(async move |args| me.peer_candidates(&args.id, &args.query))?;
    let me = engine.clone();
    host.handle::<intents::SessionPeerSnippet>(async move |args| me.peer_snippet(&args.id, &args.peer_id))?;
    let me = engine.clone();
    host.handle::<intents::SessionPromptHistory>(async move |args| Ok(me.need(&args.id)?.prompt_history(args.scope.unwrap_or(PromptHistoryScope::Project))))?;
    let me = engine.clone();
    host.handle::<intents::SessionItems>(async move |args| Ok(me.need(&args.id)?.items_snapshot()))
}

fn register_changes(host: &Rc<AppHost>, engine: &Rc<SessionEngine>) -> Result<()> {
    let me = engine.clone();
    host.handle::<intents::SessionChangesWatch>(async move |args| {
        me.changes.watch(&args.id, &args.viewer, args.on);
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionChangesScope>(async move |args| {
        let Some(scope) = ChangesScope::parse(&args.scope) else { bail!("{}", t!("Unknown scope.")) };
        me.changes.set_scope(&args.id, scope);
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionGitAction>(async move |args| {
        drop(me.need(&args.id)?.send_as(COMMIT_PROMPT, &t!("Please commit the changes.")));
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionFileDiff>(async move |args| Ok(me.changes.file_diff(&args.id, &args.path).await))?;
    let me = engine.clone();
    host.handle::<intents::SessionFile>(async move |args| me.changes.file(&args.id, &args.path).await)?;
    let me = engine.clone();
    host.handle::<intents::SessionFileTree>(async move |args| me.changes.file_tree(&args.id).await)?;
    let me = engine.clone();
    host.handle::<intents::SessionFileSave>(async move |args| {
        let options = SaveFileOptions { base_stamp: args.base_stamp, force: args.force == Some(true) };
        me.changes.save_file(&args.id, &args.path, &args.content, options).await
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionReviewAdd>(async move |args| {
        let comment = ReviewComment { id: String::new(), path: args.path, line: args.line, side: args.side, line_text: args.line_text, text: args.text };
        me.changes.add_comment(&args.id, comment);
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionReviewEdit>(async move |args| {
        me.changes.edit_comment(&args.id, &args.comment_id, &args.text);
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionReviewRemove>(async move |args| {
        me.changes.remove_comment(&args.id, &args.comment_id);
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionReviewSubmit>(async move |args| {
        let session = me.need(&args.id)?;
        let comments = me.changes.take_comments(&args.id);
        if !comments.is_empty() {
            session.send(&review_message(&comments), Vec::new());
        }
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionReviewDraft>(async move |args| {
        let session = me.need(&args.id)?;
        let comments = me.changes.take_comments(&args.id);
        if !comments.is_empty() {
            let draft = format!("{}\n", review_message(&comments));
            session.inject_composer(ComposerInjection { draft, prepend: Some(true), ..ComposerInjection::default() });
        }
        Ok(())
    })?;
    let me = engine.clone();
    host.handle::<intents::SessionImage>(async move |args| Ok(me.need(&args.id)?.image(&args.image_id)))
}
