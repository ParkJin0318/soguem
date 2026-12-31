use zodlite::{boolean, object, shape, string};

use super::{by_id, none};
use crate::protocol::*;
use crate::wire::{IDArgs, NoArgs};

intents! {
    "desktop.refresh" => DesktopRefresh(NoArgs) -> DesktopStatusValue = none();
    "desktop.apps" => DesktopApps(IDArgs) -> Vec<DesktopAppChoice> = by_id();
    "desktop.attach" => DesktopAttach(DesktopAttachArgs) -> DesktopSessionValue = object(shape! { "id": string(), "app": string() });
    "desktop.detach" => DesktopDetach(DesktopDetachArgs) -> () = object(shape! { "id": string(), "app": string() });
    "desktop.cursor" => DesktopCursor(DesktopCursorArgs) -> () = object(shape! { "id": string(), "on": boolean() });
}
