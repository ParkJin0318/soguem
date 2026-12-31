use zodlite::{boolean, enumeration, object, shape, string};

use super::{by_id, none};
use crate::protocol::*;
use crate::wire::{IDArgs, NoArgs};

intents! {
    "devices.refresh" => DevicesRefresh(NoArgs) -> () = none();
    "devices.attach" => DevicesAttach(DevicesAttachArgs) -> DeviceSessionValue = object(shape! { "id": string(), "device": string() });
    "devices.detach" => DevicesDetach(IDArgs) -> () = by_id();
    "devices.shutdown" => DevicesShutdown(DevicesShutdownArgs) -> () = object(shape! { "device": string() });
    "devices.record" => DevicesRecord(DevicesRecordArgs) -> () = object(shape! {
        "id": string(),
        "action": enumeration(DeviceRecordAction::ALL),
        "closing": boolean().optional(),
    });
    "devices.screenshot" => DevicesScreenshot(IDArgs) -> () = by_id();
    "devices.dismiss" => DevicesDismiss(DevicesDismissArgs) -> () = object(shape! { "id": string(), "notice": string() });
}
