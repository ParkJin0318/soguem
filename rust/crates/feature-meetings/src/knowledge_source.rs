use std::rc::Rc;

use indexmap::IndexMap;
use jskit::rt::{LocalFuture, boxed};
use jskit::{Result, text};
use server_data::retrieval::chunk::Chunk;
use server_data::{DocumentInfo, IndexDocument, TextSection, markdown_chunks, text_chunks};
use server_host::{KnowledgeEntry, KnowledgeSource, KnowledgeTarget};
use sha2::{Digest, Sha256};
use shared_base::{from_iso, local_day_time, t};
use shared_protocol::KnowledgeSourceName;

use crate::meeting::Meeting;

const TRANSCRIPT_ANCHOR: &str = "transcript";

const DOCUMENT_FORMAT: i64 = 2;

pub type MeetingsReading = Rc<dyn Fn() -> LocalFuture<Result<Option<Rc<Vec<Rc<Meeting>>>>>>>;

fn hash(meeting: &Meeting) -> String {
    let text = format!("{DOCUMENT_FORMAT}\n{}\n{}\n{}", meeting.title, meeting.summary, meeting.transcript);
    Sha256::digest(text).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn indexable(meeting: &Meeting) -> bool {
    !text::trim(&meeting.summary).is_empty() || !text::trim(&meeting.transcript).is_empty()
}

pub fn meeting_document(meeting: &Meeting) -> IndexDocument {
    let section = TextSection { heading: Some("전사".to_owned()), text: meeting.transcript.clone() };
    let summary = markdown_chunks(&meeting.summary, &meeting.title, None).chunks.into_iter().map(|chunk| (chunk, true));
    let transcript =
        text_chunks(&meeting.title, &[section], None).into_iter().map(|chunk| (Chunk { anchor: Some(TRANSCRIPT_ANCHOR.to_owned()), ..chunk }, false));
    let numbered = |(ord, (chunk, dense)): (usize, (Chunk, bool))| Chunk { ord: ord as i64, ..chunk }.indexed(dense);
    IndexDocument {
        source: "meeting".to_owned(),
        r#ref: meeting.id.clone(),
        title: meeting.title.clone(),
        hash: hash(meeting),
        info: DocumentInfo {
            description: None,
            r#type: Some("meeting".to_owned()),
            updated: Some(meeting.started_at.as_ref().unwrap_or(&meeting.scheduled_at).clone()),
            location: Some(format!("soguem meeting show {}", meeting.id)),
        },
        chunks: summary.chain(transcript).enumerate().map(numbered).collect(),
    }
}

struct MeetingKnowledge {
    meetings: MeetingsReading,
}

pub fn meeting_knowledge_source(meetings: MeetingsReading) -> Rc<dyn KnowledgeSource> {
    Rc::new(MeetingKnowledge { meetings })
}

impl KnowledgeSource for MeetingKnowledge {
    fn name(&self) -> KnowledgeSourceName {
        KnowledgeSourceName::Meeting
    }

    fn label(&self) -> String {
        t!("Meeting")
    }

    fn section(&self) -> Option<String> {
        Some("meetings".to_owned())
    }

    fn entries(&self) -> LocalFuture<Result<Vec<KnowledgeEntry>>> {
        let reading = (self.meetings)();
        boxed(async move {
            let meetings = reading.await?.unwrap_or_default();
            let known = meetings.iter().filter(|meeting| indexable(meeting));
            Ok(known.map(|meeting| KnowledgeEntry { reference: meeting.id.clone(), hash: hash(meeting) }).collect())
        })
    }

    fn load(&self, reference: &str) -> LocalFuture<Result<Option<IndexDocument>>> {
        let (reading, reference) = ((self.meetings)(), reference.to_owned());
        boxed(async move {
            let meetings = reading.await?.unwrap_or_default();
            let found = meetings.iter().find(|meeting| meeting.id == reference);
            Ok(found.filter(|meeting| indexable(meeting)).map(|meeting| meeting_document(meeting)))
        })
    }

    fn target(&self, reference: &str) -> Option<KnowledgeTarget> {
        let args = IndexMap::from([("meetingID".to_owned(), reference.to_owned())]);
        Some(KnowledgeTarget { section: "meetings".to_owned(), args: Some(args) })
    }

    fn locate(&self, reference: &str, anchor: &str) -> Option<String> {
        (anchor == TRANSCRIPT_ANCHOR).then(|| format!("soguem meeting show {} --part transcript", text::slice(reference, 0, 8)))
    }

    fn describe(&self, _reference: &str, info: &DocumentInfo) -> Option<String> {
        info.updated.as_deref().and_then(from_iso).map(local_day_time)
    }
}
