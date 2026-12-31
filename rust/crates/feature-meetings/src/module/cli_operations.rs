use std::rc::Rc;

use jskit::rt::{LocalFuture, boxed, ready};
use jskit::{Result, Value, bail, err, json, text};
use serde::Serialize;
use serde::de::DeserializeOwned;
use server_host::pick_by_id;
use shared_protocol::{IDArgs, MeetingDeleteReply};
use soguem_tools::{
    APP_MEETING_PARTS, APP_OPERATIONS, AppMeeting, AppMeetingPart, MeetingListArgs, MeetingRenameArgs, MeetingRenameSpeakerArgs, MeetingShowArgs,
};
use zodlite::{Schema, enumeration, number, object, shape, string};

use super::args::{id_args, parse_args};
use super::presentation::{app_meeting, app_meeting_document, app_meeting_export};
use super::search::{MeetingRank, ranked_meetings};
use crate::meeting::{Meeting, speaker_labels};
use crate::meeting_center::MeetingCenter;

pub type OperationHandler = Rc<dyn Fn(Option<Value>) -> LocalFuture<Result<Value>>>;

pub type CenterWork = Box<dyn FnOnce(Rc<MeetingCenter>) -> LocalFuture<Result<()>>>;

pub trait MeetingCliHost {
    fn register(&self, name: &str, handler: OperationHandler) -> Result<()>;
    fn center(&self) -> Option<Rc<MeetingCenter>>;
    fn rank(&self) -> MeetingRank;
    fn act(&self, run: CenterWork) -> LocalFuture<Result<()>>;
    fn delete_meeting(&self, id: &str) -> LocalFuture<Result<MeetingDeleteReply>>;
}

pub(crate) fn checked_handler<A, R>(name: &str, schema: Schema, handler: impl AsyncFn(A) -> Result<R> + 'static) -> OperationHandler
where
    A: DeserializeOwned + 'static,
    R: Serialize + 'static,
{
    let name = name.to_owned();
    let handler = Rc::new(handler);
    Rc::new(move |args| match parse_args::<A>(&name, &schema, args) {
        Err(error) => ready(Err(error)),
        Ok(args) => {
            let handler = handler.clone();
            boxed(async move { handler(args).await.map(json::to_value) })
        }
    })
}

async fn all_meetings(host: &dyn MeetingCliHost) -> Result<Rc<Vec<Rc<Meeting>>>> {
    let center = host.center().ok_or_else(|| err!("앱이 아직 준비 중입니다. 잠시 뒤 다시 실행해 주십시오."))?;
    center.meetings().await
}

async fn find(host: &dyn MeetingCliHost, id: &str) -> Result<Rc<Meeting>> {
    let meetings = all_meetings(host).await?;
    pick_by_id(&meetings, id, |meeting| &meeting.id, "미팅").cloned()
}

async fn list(host: &dyn MeetingCliHost, MeetingListArgs { query, limit }: MeetingListArgs) -> Result<Vec<AppMeeting>> {
    let meetings = all_meetings(host).await?;
    let limit = limit.map_or(meetings.len(), |limit| limit.0 as usize);
    Ok(match query.filter(|query| !text::trim(query).is_empty()) {
        None => meetings.iter().take(limit).map(|meeting| app_meeting(meeting)).collect(),
        Some(query) => {
            let ranked = ranked_meetings(&meetings, &query, limit as i64, &host.rank(), None).await;
            ranked.iter().take(limit).map(|ranked| app_meeting(&ranked.meeting)).collect()
        }
    })
}

pub fn register_meeting_cli_operations(host: Rc<dyn MeetingCliHost>) -> Result<()> {
    let own = host.clone();
    let schema = object(shape! { "query": string().optional(), "limit": number().int().positive().optional() });
    let handler = async move |args: MeetingListArgs| list(&*own, args).await;
    host.register(APP_OPERATIONS.meeting_list, checked_handler(APP_OPERATIONS.meeting_list, schema, handler))?;

    let own = host.clone();
    let schema = object(shape! { "id": string(), "part": enumeration(APP_MEETING_PARTS).optional() });
    let handler = async move |args: MeetingShowArgs| {
        let meeting = find(&*own, &args.id).await?;
        Ok(app_meeting_document(&meeting, args.part.unwrap_or(AppMeetingPart::Summary)))
    };
    host.register(APP_OPERATIONS.meeting_show, checked_handler(APP_OPERATIONS.meeting_show, schema, handler))?;

    let own = host.clone();
    let handler = async move |args: IDArgs| Ok(app_meeting_export(&*find(&*own, &args.id).await?));
    host.register(APP_OPERATIONS.meeting_export, checked_handler(APP_OPERATIONS.meeting_export, id_args(), handler))?;

    let own = host.clone();
    let schema = object(shape! { "id": string(), "title": string() });
    let handler = async move |MeetingRenameArgs { id, title }: MeetingRenameArgs| {
        let meeting = find(&*own, &id).await?;
        if text::trim(&title).is_empty() {
            bail!("제목을 입력해 주십시오.");
        }
        let target = meeting.id.clone();
        own.act(Box::new(move |center| boxed(async move { center.rename_meeting(&target, &title).await }))).await?;
        Ok(app_meeting(&*find(&*own, &meeting.id).await?))
    };
    host.register(APP_OPERATIONS.meeting_rename, checked_handler(APP_OPERATIONS.meeting_rename, schema, handler))?;

    let own = host.clone();
    let schema = object(shape! { "id": string(), "label": string(), "name": string() });
    let handler = async move |MeetingRenameSpeakerArgs { id, label, name }: MeetingRenameSpeakerArgs| {
        let meeting = find(&*own, &id).await?;
        let labels = speaker_labels(&meeting);
        if !labels.contains(&label) {
            let known = if labels.is_empty() { String::new() } else { format!(" (있는 라벨: {})", labels.join(", ")) };
            bail!("없는 화자 라벨입니다: {label}{known}");
        }
        let target = meeting.id.clone();
        own.act(Box::new(move |center| boxed(async move { center.rename_speaker(&target, &label, &name).await }))).await?;
        Ok(app_meeting_document(&*find(&*own, &meeting.id).await?, AppMeetingPart::Transcript))
    };
    host.register(APP_OPERATIONS.meeting_rename_speaker, checked_handler(APP_OPERATIONS.meeting_rename_speaker, schema, handler))?;

    let own = host.clone();
    let handler = async move |args: IDArgs| {
        let meeting = find(&*own, &args.id).await?;
        if !own.delete_meeting(&meeting.id).await?.deleted {
            bail!("녹음 중인 미팅은 지울 수 없습니다.");
        }
        Ok(app_meeting(&meeting))
    };
    host.register(APP_OPERATIONS.meeting_delete, checked_handler(APP_OPERATIONS.meeting_delete, id_args(), handler))
}
