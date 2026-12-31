use jskit::re;
use zodlite::{Schema, object, shape, string};

use super::no_args;
use crate::protocol;
use crate::protocol::*;
use crate::wire::NoArgs;

fn device_id() -> Schema {
    string().regex(re!("^[A-Za-z0-9_-]{8,100}$"))
}

fn by_device() -> Schema {
    object(shape! { "deviceId": device_id() })
}

fn subscription() -> Schema {
    object(shape! { "endpoint": string().url(), "keys": object(shape! { "p256dh": string().min(1), "auth": string().min(1) }) })
}

intents! {
    "remote.refresh" => RemoteRefresh(NoArgs) -> protocol::RemoteStatus = no_args().optional();
    "remote.serve" => RemoteServe(NoArgs) -> RemoteServeReply = no_args().optional();
    "remote.device.remove" => RemoteDeviceRemove(RemoteDeviceArgs) -> () = by_device();
    "remote.push.key" => RemotePushKey(NoArgs) -> RemotePushKeyReply = no_args().optional();
    "remote.push.subscribe" => RemotePushSubscribe(RemotePushSubscribeArgs) -> () = object(shape! {
        "deviceId": device_id(), "label": string().max(60).optional(), "subscription": subscription(),
    });
    "remote.push.test" => RemotePushTest(RemoteDeviceArgs) -> RemotePushTestReply = by_device();
    "remote.viewing" => RemoteViewing(RemoteViewingArgs) -> () = object(shape! { "deviceId": device_id(), "sessionID": string().optional() });
    "remote.pair.start" => RemotePairStart(NoArgs) -> RemotePairCode = no_args().optional();
    "remote.pair.reset" => RemotePairReset(NoArgs) -> protocol::RemoteStatus = no_args().optional();
}
