use std::rc::Rc;
use std::time::Instant;

use feature_meetings::{Meeting, meeting_document, meeting_schema};
use indexmap::IndexMap;
use jskit::num::{round, to_string};
use jskit::rt::ready;
use jskit::{Result, Value, err, json, text};
use rusqlite::{Connection, OpenFlags};
use server_data::{PgParameter, SyncEntry, sync_source};

use super::eval_database::EvalDatabase;
use super::flags::Flags;
use super::models::EmbedModel;
use super::results_folder;

const KIND: &str = "meeting";

fn dumped(database: &EvalDatabase, dump: &str) -> Result<Vec<String>> {
    database.restore(dump)?;
    let rows = database.connection.query("SELECT doc FROM public.entities WHERE kind = $1", &[PgParameter::from(KIND)])?;
    Ok(rows.iter().map(|row| row.text("doc")).collect())
}

pub fn stored(path: &str) -> Result<Vec<String>> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut reading = db.prepare("SELECT json FROM entities WHERE kind = ?1")?;
    Ok(reading.query_map([KIND], |row| row.get(0))?.collect::<Result<_, _>>()?)
}

/// The newest first; a row that does not fit the schema is left out.
pub fn read_meetings(rows: &[String]) -> Result<Vec<Meeting>> {
    let schema = meeting_schema();
    let raw: Vec<Value> = rows.iter().map(|row| json::parse(row).ok_or_else(|| err!("미팅 JSON 을 읽지 못했습니다"))).collect::<Result<_>>()?;
    let mut meetings: Vec<Meeting> = raw.iter().filter_map(|raw| schema.decode(raw).ok()).collect();
    let at = |meeting: &Meeting| meeting.started_at.as_ref().unwrap_or(&meeting.scheduled_at).clone();
    meetings.sort_by(|left, right| text::compare(&at(right), &at(left)));
    Ok(meetings)
}

fn indexable(meeting: &Meeting) -> bool {
    !text::trim(&meeting.summary).is_empty() || !text::trim(&meeting.transcript).is_empty()
}

pub async fn command(args: Vec<String>) -> Result<()> {
    let flags = Flags::new(args);
    let path = flags.value("--db").ok_or_else(|| err!("--db <soguem.dump 나 soguem.sqlite3 사본> 을 주십시오"))?;
    let database = EvalDatabase::open(&results_folder().to_string_lossy())?;
    let rows = if path.ends_with(".dump") { dumped(&database, path)? } else { stored(path)? };
    let meetings = read_meetings(&rows)?;
    let total = meetings.len();
    let documents: Rc<IndexMap<String, _>> =
        Rc::new(meetings.iter().filter(|meeting| indexable(meeting)).map(|meeting| (meeting.id.clone(), meeting_document(meeting))).collect());
    println!("미팅 {total}건(색인 {}건)", documents.len());

    let model = EmbedModel::new("eval-m-embed")?;
    let index = database.index("meetings_index")?;
    let entries: Vec<SyncEntry> = documents.iter().map(|(id, document)| SyncEntry { r#ref: id.clone(), hash: document.hash.clone() }).collect();
    sync_source(&index, KIND, &entries, &|reference| ready(Ok(documents.get(reference).cloned()))).await?;
    let pending = index.pending_embeddings(1_000_000)?.len();
    let started = Instant::now();
    model.embed(&index, 1.0, None).await?;
    let seconds = round(started.elapsed().as_secs_f64() * 10.0) / 10.0;
    println!("임베딩 {pending}조각 {}초 {}", to_string(seconds), json::stringify(&index.stats()?));
    index.close();
    Ok(())
}
