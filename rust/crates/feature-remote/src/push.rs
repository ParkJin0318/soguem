use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use futures::future::join_all;
use httpkit::Fetch;
use indexmap::IndexMap;
use jskit::{Result, text, time};
use serde::{Deserialize, Serialize};
use server_data::{EntityKind, LocalStore};
use server_host::SessionAttentionNotice;
use shared_base::t;
use shared_protocol::{REMOTE_VIEWING_LEASE_MS, RemoteDevice, RemotePushPayload, RemotePushSubscribeArgs, RemotePushSubscription, RemotePushTestReply};
use soguem_tools::encode_uri_component;
use zodlite::{Schema, literal, object, shape, string};

use crate::web_push::{PrivateJwk, SendPushOptions, VapidKeys, generate_vapid_keys, send_push};

const VAPID_ID: &str = "default";
const FALLBACK_SUBJECT: &str = "https://github.com/ParkJin0318/soguem";

pub(crate) fn subscription_schema() -> Schema {
    object(shape! {
        "endpoint": string().url(),
        "keys": object(shape! { "p256dh": string().min(1), "auth": string().min(1) }),
    })
}

fn device_schema() -> Schema {
    object(shape! {
        "id": string(),
        "label": string(),
        "subscription": subscription_schema().optional(),
        "lastSeen": string(),
        "lastError": string().optional(),
    })
}

fn vapid_schema() -> Schema {
    object(shape! {
        "id": literal(VAPID_ID),
        "publicKey": string(),
        "privateJwk": object(shape! {
            "kty": string().optional(), "crv": string().optional(), "d": string(), "x": string().optional(), "y": string().optional(),
        }),
    })
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceRow {
    id: String,
    label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    subscription: Option<RemotePushSubscription>,
    last_seen: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_error: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VapidRow {
    id: String,
    public_key: String,
    private_jwk: PrivateJwk,
}

pub type PushNotice = SessionAttentionNotice;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PushCount {
    pub sent: usize,
    pub failed: usize,
}

pub struct PhonePushDeps {
    pub store: Rc<LocalStore>,
    pub changed: Rc<dyn Fn() -> Result<()>>,
    pub origin: Rc<dyn Fn() -> Option<String>>,
    pub fetcher: Option<Fetch>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
}

struct Lease {
    session_id: String,
    until: i64,
}

pub struct PhonePush {
    deps: PhonePushDeps,
    viewing: RefCell<IndexMap<String, Lease>>,
    vapid: OnceCell<Result<VapidKeys>>,
}

impl PhonePush {
    pub fn new(deps: PhonePushDeps) -> PhonePush {
        PhonePush { deps, viewing: RefCell::default(), vapid: OnceCell::new() }
    }

    fn now(&self) -> i64 {
        self.deps.now.as_ref().map_or_else(time::now_ms, |now| now())
    }

    pub fn keys(&self) -> Result<VapidKeys> {
        self.vapid.get_or_init(|| self.saved_or_new_keys()).clone()
    }

    fn saved_or_new_keys(&self) -> Result<VapidKeys> {
        if let Some(saved) = self.deps.store.fetch::<VapidRow>(EntityKind::RemoteVapid, VAPID_ID, &vapid_schema())? {
            return Ok(VapidKeys { public_key: saved.public_key, private_jwk: saved.private_jwk });
        }
        let keys = generate_vapid_keys();
        let row = VapidRow { id: VAPID_ID.to_owned(), public_key: keys.public_key.clone(), private_jwk: keys.private_jwk.clone() };
        self.deps.store.upsert(EntityKind::RemoteVapid, &row)?;
        Ok(keys)
    }

    pub fn devices(&self) -> Result<Vec<RemoteDevice>> {
        let mut rows = self.rows()?;
        rows.sort_by(|left, right| text::compare(&right.last_seen, &left.last_seen));
        Ok(rows
            .into_iter()
            .map(|row| RemoteDevice {
                id: row.id,
                label: row.label,
                subscribed: row.subscription.is_some(),
                last_seen: row.last_seen,
                last_error: row.last_error,
            })
            .collect())
    }

    pub fn subscribe(&self, args: RemotePushSubscribeArgs) -> Result<()> {
        let known = self.device(&args.device_id)?;
        let given = args.label.as_deref().map(text::trim).filter(|label| !label.is_empty()).map(str::to_owned);
        let label = given.or_else(|| known.map(|row| row.label).filter(|label| !label.is_empty())).unwrap_or_else(|| t!("Phone"));
        self.save(&DeviceRow { id: args.device_id, label, subscription: Some(args.subscription), last_seen: time::iso(self.now()), last_error: None })
    }

    pub fn resubscribe(&self, old_endpoint: &str, subscription: RemotePushSubscription) -> Result<bool> {
        let known = |row: &DeviceRow| row.subscription.as_ref().is_some_and(|current| current.endpoint == old_endpoint);
        let Some(row) = self.rows()?.into_iter().find(known) else { return Ok(false) };
        self.save(&DeviceRow { subscription: Some(subscription), last_seen: time::iso(self.now()), last_error: None, ..row })?;
        Ok(true)
    }

    pub fn remove(&self, device_id: &str) -> Result<()> {
        self.deps.store.delete(EntityKind::RemoteDevice, device_id)?;
        self.viewing.borrow_mut().shift_remove(device_id);
        (self.deps.changed)()
    }

    pub fn set_viewing(&self, device_id: &str, session_id: Option<&str>) {
        let until = self.now() + REMOTE_VIEWING_LEASE_MS;
        let mut viewing = self.viewing.borrow_mut();
        match session_id {
            None => drop(viewing.shift_remove(device_id)),
            Some(session_id) => drop(viewing.insert(device_id.to_owned(), Lease { session_id: session_id.to_owned(), until })),
        }
    }

    pub fn is_viewing(&self, device_id: &str, session_id: &str) -> bool {
        let now = self.now();
        self.viewing.borrow().get(device_id).is_some_and(|lease| lease.session_id == session_id && lease.until > now)
    }

    pub async fn notify(&self, notice: &PushNotice) -> Result<PushCount> {
        let payload = RemotePushPayload {
            title: notice.title.clone(),
            body: notice.body.clone(),
            tag: Some(notice.session_id.clone()),
            url: format!("/#/s/{}", encode_uri_component(&notice.session_id)),
            session_id: Some(notice.session_id.clone()),
        };
        self.deliver(&payload, |row| !self.is_viewing(&row.id, &notice.session_id)).await
    }

    pub async fn test(&self, device_id: &str) -> Result<RemotePushTestReply> {
        let failed = |error: String| RemotePushTestReply { ok: false, error: Some(error) };
        if self.device(device_id)?.is_none_or(|row| row.subscription.is_none()) {
            return Ok(failed(t!("This device has no push subscription. Allow notifications, then try again.")));
        }
        let payload =
            RemotePushPayload { title: "soguem".to_owned(), body: t!("Notifications reach this device."), url: "/".to_owned(), ..RemotePushPayload::default() };
        if self.deliver(&payload, |row| row.id == device_id).await?.sent > 0 {
            return Ok(RemotePushTestReply { ok: true, error: None });
        }
        let after = self.device(device_id)?.and_then(|row| row.last_error);
        Ok(failed(after.unwrap_or_else(|| t!("Couldn't send the push."))))
    }

    async fn deliver(&self, payload: &RemotePushPayload, include: impl Fn(&DeviceRow) -> bool) -> Result<PushCount> {
        let targets: Vec<(DeviceRow, RemotePushSubscription)> =
            self.rows()?.into_iter().filter(include).filter_map(|row| row.subscription.clone().map(|subscription| (row, subscription))).collect();
        if targets.is_empty() {
            return Ok(PushCount::default());
        }
        let keys = self.keys()?;
        let subject = (self.deps.origin)().filter(|origin| origin.starts_with("https://")).unwrap_or_else(|| FALLBACK_SUBJECT.to_owned());
        let (keys, subject) = (&keys, subject.as_str());
        let sending = targets.into_iter().map(async |(row, subscription)| {
            let options = SendPushOptions { fetcher: self.deps.fetcher.clone(), urgency: None };
            let result = send_push(&subscription, payload, keys, subject, options).await;
            if result.ok {
                self.save(&DeviceRow { last_error: None, ..row })?;
                return Ok(true);
            }
            self.save(&DeviceRow {
                subscription: row.subscription.filter(|_| !result.gone),
                last_error: Some(result.error.unwrap_or_else(|| t!("Status {status}", status = result.status))),
                ..row
            })?;
            Ok(false)
        });
        let outcomes = join_all(sending).await.into_iter().collect::<Result<Vec<bool>>>()?;
        let sent = outcomes.iter().filter(|sent| **sent).count();
        Ok(PushCount { sent, failed: outcomes.len() - sent })
    }

    fn device(&self, id: &str) -> Result<Option<DeviceRow>> {
        self.deps.store.fetch(EntityKind::RemoteDevice, id, &device_schema())
    }

    fn rows(&self) -> Result<Vec<DeviceRow>> {
        self.deps.store.fetch_all(EntityKind::RemoteDevice, &device_schema(), None)
    }

    fn save(&self, row: &DeviceRow) -> Result<()> {
        self.deps.store.upsert(EntityKind::RemoteDevice, row)?;
        (self.deps.changed)()
    }
}
