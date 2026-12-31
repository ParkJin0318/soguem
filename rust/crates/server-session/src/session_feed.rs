use std::collections::HashMap;
use std::rc::Rc;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use shared_protocol::{ComposerInjection, SessionItemsPatch, WireImage, WireQueuedMessage};
use shared_session::{
    CommandCatalog, CommandEntry, ConversationItem, ConversationModel, ImageAttachment, LiveSessionStatus, QueuedMessage, SessionCommand, split_attachments,
};

pub const INJECTION_REPLAY_MS: i64 = 3_000;

#[derive(Clone, Debug, PartialEq)]
pub struct ItemsDiff {
    pub ids: Option<Vec<String>>,
    pub upsert: Vec<Rc<ConversationItem>>,
}

pub fn diff_items(previous: &[Rc<ConversationItem>], next: &[Rc<ConversationItem>]) -> Option<ItemsDiff> {
    let same_order = next.len() >= previous.len() && previous.iter().zip(next).all(|(before, after)| Rc::ptr_eq(before, after) || before.id == after.id);
    if same_order {
        let changed = next.iter().enumerate().filter(|(index, item)| !previous.get(*index).is_some_and(|before| Rc::ptr_eq(before, item)));
        let upsert: Vec<_> = changed.map(|(_, item)| item.clone()).collect();
        return (!upsert.is_empty()).then_some(ItemsDiff { ids: None, upsert });
    }
    let by_id: HashMap<&str, &Rc<ConversationItem>> = previous.iter().map(|item| (item.id.as_str(), item)).collect();
    Some(ItemsDiff {
        ids: Some(next.iter().map(|item| item.id.clone()).collect()),
        upsert: next.iter().filter(|item| !by_id.get(item.id.as_str()).is_some_and(|before| Rc::ptr_eq(before, item))).cloned().collect(),
    })
}

fn wire_image(image: &ImageAttachment) -> WireImage {
    WireImage { id: image.id.clone(), media_type: image.media_type.clone(), data: BASE64_STANDARD.encode(&image.data) }
}

pub fn wire_queued(message: &QueuedMessage) -> WireQueuedMessage {
    let split = split_attachments(&message.text);
    WireQueuedMessage {
        id: message.id.clone(),
        text: split.text,
        images: message.images.iter().map(wire_image).collect(),
        files: Some(split.files).filter(|files| !files.is_empty()),
        snippets: Some(split.snippets).filter(|snippets| !snippets.is_empty()),
    }
}

struct HeldInjection {
    injection: ComposerInjection,
    until: i64,
}

pub struct FeedView {
    pub seq: i64,
    pub items: Vec<Rc<ConversationItem>>,
    pub held: Option<ComposerInjection>,
}

pub struct SessionFeed {
    seq: i64,
    last_items: Vec<Rc<ConversationItem>>,
    commands_memo: Option<(Rc<Vec<SessionCommand>>, Vec<CommandEntry>)>,
    queued_memo: Option<(Vec<Rc<QueuedMessage>>, Vec<WireQueuedMessage>)>,
    viewed: bool,
    held: Option<HeldInjection>,
}

impl SessionFeed {
    pub fn new(items: Vec<Rc<ConversationItem>>) -> Self {
        SessionFeed { seq: 0, last_items: items, commands_memo: None, queued_memo: None, viewed: false, held: None }
    }

    pub fn seq(&self) -> i64 {
        self.seq
    }

    pub fn accept(&mut self, snapshot: &ConversationModel) -> Option<SessionItemsPatch> {
        let patch = diff_items(&self.last_items, &snapshot.items);
        self.last_items.clone_from(&snapshot.items);
        let ItemsDiff { ids, upsert } = patch?;
        self.seq += 1;
        Some(SessionItemsPatch { seq: self.seq, ids, upsert })
    }

    pub fn queued(&mut self, source: &[Rc<QueuedMessage>]) -> Vec<WireQueuedMessage> {
        if let Some((known, wire)) = &self.queued_memo
            && known.len() == source.len()
            && known.iter().zip(source).all(|(known, message)| Rc::ptr_eq(known, message))
        {
            return wire.clone();
        }
        let wire: Vec<_> = source.iter().map(|message| wire_queued(message)).collect();
        self.queued_memo = Some((source.to_vec(), wire.clone()));
        wire
    }

    pub fn commands(&mut self, status: &LiveSessionStatus) -> Vec<CommandEntry> {
        if let Some((commands, entries)) = &self.commands_memo
            && Rc::ptr_eq(commands, &status.commands)
        {
            return entries.clone();
        }
        let entries = CommandCatalog::entries(status);
        self.commands_memo = Some((status.commands.clone(), entries.clone()));
        entries
    }

    pub fn view(&mut self, now: i64) -> FeedView {
        self.viewed = true;
        let held = self.held.take().filter(|held| now <= held.until);
        FeedView { seq: self.seq, items: self.last_items.clone(), held: held.map(|held| held.injection) }
    }

    pub fn hold(&mut self, injection: &ComposerInjection, now: i64) -> bool {
        if injection.prepend != Some(true) {
            let until = if self.viewed { now + INJECTION_REPLAY_MS } else { i64::MAX };
            self.held = Some(HeldInjection { injection: injection.clone(), until });
        }
        self.viewed
    }
}
