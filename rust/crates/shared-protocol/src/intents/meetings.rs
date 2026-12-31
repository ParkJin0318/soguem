use zodlite::{boolean, enumeration, object, shape, string};

use super::{by_id, none};
use crate::protocol;
use crate::protocol::*;
use crate::wire::{IDArgs, NoArgs};

intents! {
    "meetings.detail" => MeetingsDetail(IDArgs) -> protocol::MeetingDetail = by_id();
    "meetings.search" => MeetingsSearch(MeetingsSearchArgs) -> MeetingsListValue = object(shape! { "query": string(), "rerank": boolean().optional() });
    "meetings.document" => MeetingsDocument(MeetingsDocumentArgs) -> MeetingDocumentReply = object(shape! {
        "id": string(), "kind": enumeration(MeetingDocumentKind::ALL),
    });
    "meetings.start" => MeetingsStart(MeetingStartArgs) -> MeetingStartReply = object(shape! { "fromPrompt": boolean().optional() }).optional();
    "meetings.pause" => MeetingsPause(NoArgs) -> () = none();
    "meetings.resume" => MeetingsResume(NoArgs) -> () = none();
    "meetings.stop" => MeetingsStop(NoArgs) -> MeetingStopReply = none();
    "meetings.retryMic" => MeetingsRetryMic(NoArgs) -> () = none();
    "meetings.dismissPrompt" => MeetingsDismissPrompt(NoArgs) -> () = none();
    "meetings.reprocess" => MeetingsReprocess(MeetingsReprocessArgs) -> MeetingReprocessReply = object(shape! {
        "id": string(), "summaryOnly": boolean().optional(), "normalize": boolean().optional(),
    });
    "meetings.import" => MeetingsImport(MeetingsImportArgs) -> MeetingImportReply = object(shape! { "path": string().min(1) });
    "meetings.rename" => MeetingsRename(MeetingsRenameArgs) -> () = object(shape! { "id": string(), "title": string() });
    "meetings.renameSpeaker" => MeetingsRenameSpeaker(MeetingsRenameSpeakerArgs) -> () = object(shape! {
        "id": string(), "label": string(), "name": string(),
    });
    "meetings.delete" => MeetingsDelete(IDArgs) -> MeetingDeleteReply = by_id();
}
