use std::cell::RefCell;
use std::rc::Rc;
use std::sync::LazyLock;

use indexmap::IndexMap;
use jskit::{Num, Result, bail, time};
use serde::{Deserialize, Serialize};
use server_data::{EntityKind, LocalStore};
use shared_base::{now, t};
use shared_session::{AgentKind, EarlierSession, SessionSearchHit};
use zodlite::{Schema, array, enumeration, object, shape, string};

pub(crate) static LIVE_SESSION_TAB: LazyLock<Schema> = LazyLock::new(|| {
    let agent = || enumeration(AgentKind::ALL);
    let earlier = object(shape! { "sessionID": string(), "agent": agent(), "cwd": string() });
    object(shape! {
        "id": string(),
        "agent": agent().optional().catch_absent(),
        "cwd": string().optional(),
        "title": string().optional(),
        "updatedAt": string().optional(),
        "interruptedAt": string().optional(),
        "archivedAt": string().optional(),
        "pinnedAt": string().optional(),
        "createdAt": string().optional(),
        "parent": string().optional(),
        "earlier": array(earlier).optional().catch_absent(),
    })
});

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LiveSessionTabRecord {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interrupted_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub earlier: Option<Vec<EarlierSession>>,
}

pub struct TabRecordsInit {
    pub store: Rc<LocalStore>,
    pub directory_label: Box<dyn Fn(&str) -> String>,
}

#[derive(Clone, Debug, Default)]
pub struct ArchivedTab {
    pub cwd: Option<String>,
    pub title: Option<String>,
    pub agent: Option<AgentKind>,
}

#[derive(Default)]
struct Known {
    dormant: IndexMap<String, LiveSessionTabRecord>,
    archived: IndexMap<String, LiveSessionTabRecord>,
    saved: IndexMap<String, String>,
    pins: IndexMap<String, String>,
    created: IndexMap<String, String>,
    parents: IndexMap<String, String>,
    earlier: IndexMap<String, Vec<EarlierSession>>,
}

impl Known {
    fn read(record: LiveSessionTabRecord, known: &mut Known) {
        let id = record.id.clone();
        known.pins.extend(record.pinned_at.clone().map(|at| (id.clone(), at)));
        known.created.extend(record.created_at.clone().map(|at| (id.clone(), at)));
        known.parents.extend(record.parent.clone().map(|parent| (id.clone(), parent)));
        known.earlier.extend(record.earlier.clone().filter(|earlier| !earlier.is_empty()).map(|earlier| (id.clone(), earlier)));
        let rows = if record.archived_at.is_some() { &mut known.archived } else { &mut known.dormant };
        rows.insert(id, record);
    }

    fn with_meta(&self, record: LiveSessionTabRecord) -> LiveSessionTabRecord {
        let id = &record.id;
        LiveSessionTabRecord {
            pinned_at: self.pins.get(id).cloned(),
            created_at: self.created.get(id).cloned(),
            parent: self.parents.get(id).cloned(),
            earlier: self.earlier.get(id).cloned(),
            ..record
        }
    }

    fn signature(&self, session_id: &str, cwd: &str, title: &str, agent: AgentKind) -> String {
        let parent = self.parents.get(session_id).map_or("", String::as_str);
        let earlier = self.earlier.get(session_id).map_or(&[][..], Vec::as_slice);
        let lineage = earlier.iter().map(|each| each.session_id.as_str()).collect::<Vec<_>>().join(",");
        format!("{agent}\n{cwd}\n{title}\n{parent}\n{lineage}")
    }
}

pub struct TabRecords {
    init: TabRecordsInit,
    known: RefCell<Known>,
}

impl TabRecords {
    pub fn new(init: TabRecordsInit) -> Result<Rc<Self>> {
        let mut known = Known::default();
        for record in init.store.fetch_all(EntityKind::LiveSessionTab, &LIVE_SESSION_TAB, None)? {
            Known::read(record, &mut known);
        }
        Ok(Rc::new(TabRecords { init, known: RefCell::new(known) }))
    }

    pub fn dormant_rows(&self) -> Vec<LiveSessionTabRecord> {
        self.known.borrow().dormant.values().cloned().collect()
    }

    pub fn archived_rows(&self) -> Vec<LiveSessionTabRecord> {
        self.known.borrow().archived.values().cloned().collect()
    }

    pub fn dormant_of(&self, session_id: &str) -> Option<LiveSessionTabRecord> {
        self.known.borrow().dormant.get(session_id).cloned()
    }

    pub fn is_saved(&self, session_id: &str) -> bool {
        self.known.borrow().saved.contains_key(session_id)
    }

    pub fn pinned_at(&self, session_id: &str) -> Option<String> {
        self.known.borrow().pins.get(session_id).cloned()
    }

    pub fn created_at(&self, session_id: &str) -> Option<String> {
        self.known.borrow().created.get(session_id).cloned()
    }

    pub fn parent_of(&self, session_id: &str) -> Option<String> {
        self.known.borrow().parents.get(session_id).cloned()
    }

    pub fn earlier_of(&self, session_id: &str) -> Option<Vec<EarlierSession>> {
        self.known.borrow().earlier.get(session_id).cloned()
    }

    pub fn hit(&self, record: &LiveSessionTabRecord, at: Option<&str>) -> SessionSearchHit {
        SessionSearchHit {
            session_id: record.id.clone(),
            title: record.title.clone().unwrap_or_else(|| t!("Session")),
            directory_label: record.cwd.as_deref().map(|cwd| (self.init.directory_label)(cwd)).unwrap_or_default(),
            modified_at: Num(at.map_or(0.0, |at| time::parse(at).map_or(f64::NAN, |ms| ms as f64))),
            cwd: record.cwd.clone(),
            agent: record.agent,
            snippet: None,
        }
    }

    pub fn dormant_hits(&self) -> Vec<SessionSearchHit> {
        self.dormant_rows().iter().map(|record| self.hit(record, record.updated_at.as_deref())).collect()
    }

    pub fn archived_hits(&self) -> Vec<SessionSearchHit> {
        let mut hits: Vec<_> = self.archived_rows().iter().map(|record| self.hit(record, record.archived_at.as_deref())).collect();
        hits.sort_by(|left, right| right.modified_at.0.total_cmp(&left.modified_at.0));
        hits
    }

    fn write(&self, record: &LiveSessionTabRecord) -> Result<()> {
        self.init.store.upsert(EntityKind::LiveSessionTab, record)
    }

    pub fn save(&self, session_id: &str, cwd: &str, title: &str, agent: AgentKind, parent: Option<&str>, earlier: Option<&[EarlierSession]>) -> Result<()> {
        let id = session_id.to_owned();
        let record = {
            let mut known = self.known.borrow_mut();
            known.dormant.shift_remove(session_id);
            known.parents.extend(parent.map(|parent| (id.clone(), parent.to_owned())));
            known.earlier.extend(earlier.filter(|earlier| !earlier.is_empty()).map(|earlier| (id.clone(), earlier.to_vec())));
            let signature = known.signature(session_id, cwd, title, agent);
            if known.saved.get(session_id) == Some(&signature) {
                return Ok(());
            }
            known.saved.insert(id.clone(), signature);
            known.created.entry(id.clone()).or_insert_with(now);
            known.with_meta(LiveSessionTabRecord {
                id,
                agent: Some(agent),
                cwd: Some(cwd.to_owned()),
                title: Some(title.to_owned()),
                updated_at: Some(now()),
                ..LiveSessionTabRecord::default()
            })
        };
        self.write(&record)
    }

    pub fn mark_interrupted(&self, session_id: &str, cwd: &str, title: &str, agent: AgentKind) -> Result<()> {
        let at = now();
        let record = self.known.borrow().with_meta(LiveSessionTabRecord {
            id: session_id.to_owned(),
            agent: Some(agent),
            cwd: Some(cwd.to_owned()),
            title: Some(title.to_owned()),
            updated_at: Some(at.clone()),
            interrupted_at: Some(at),
            ..LiveSessionTabRecord::default()
        });
        self.write(&record)
    }

    fn mutate(&self, session_id: &str, apply: impl FnOnce(&mut LiveSessionTabRecord) -> bool) -> Result<Option<LiveSessionTabRecord>> {
        self.init.store.mutate(EntityKind::LiveSessionTab, session_id, &LIVE_SESSION_TAB, apply)
    }

    fn refresh_dormant(&self, session_id: &str, record: LiveSessionTabRecord) {
        if let Some(dormant) = self.known.borrow_mut().dormant.get_mut(session_id) {
            *dormant = record;
        }
    }

    pub fn clear_interrupted(&self, session_id: &str) -> Result<()> {
        if let Some(cleared) = self.mutate(session_id, |value| value.interrupted_at.take().is_some())? {
            self.refresh_dormant(session_id, cleared);
        }
        Ok(())
    }

    pub fn reopened(&self, session_id: &str) {
        let mut known = self.known.borrow_mut();
        known.dormant.shift_remove(session_id);
        known.archived.shift_remove(session_id);
    }

    pub fn forget(&self, session_id: Option<&str>) -> Result<()> {
        let Some(session_id) = session_id else { return Ok(()) };
        {
            let mut known = self.known.borrow_mut();
            known.dormant.shift_remove(session_id);
            known.saved.shift_remove(session_id);
            known.pins.shift_remove(session_id);
            known.created.shift_remove(session_id);
            known.parents.shift_remove(session_id);
            known.earlier.shift_remove(session_id);
        }
        self.init.store.delete(EntityKind::LiveSessionTab, session_id)
    }

    pub fn supersede(&self, from_id: &str, to_id: &str) -> Result<()> {
        if from_id == to_id {
            return Ok(());
        }
        let pinned_at = self.pinned_at(from_id);
        let created_at = self.created_at(from_id);
        self.forget(Some(from_id))?;
        let mut known = self.known.borrow_mut();
        if let Some(pinned_at) = pinned_at {
            known.pins.entry(to_id.to_owned()).or_insert(pinned_at);
        }
        if let Some(created_at) = created_at {
            known.created.entry(to_id.to_owned()).or_insert(created_at);
        }
        Ok(())
    }

    pub fn pin(&self, session_id: &str, pinned: bool) -> Result<()> {
        let at = pinned.then(now);
        let updated = self.mutate(session_id, |value| {
            value.pinned_at.clone_from(&at);
            true
        })?;
        let Some(updated) = updated else { bail!("{}", t!("Only sessions with a conversation can be pinned.")) };
        match at {
            Some(at) => self.known.borrow_mut().pins.insert(session_id.to_owned(), at),
            None => self.known.borrow_mut().pins.shift_remove(session_id),
        };
        self.refresh_dormant(session_id, updated);
        Ok(())
    }

    pub fn archive(&self, session_id: &str, live: ArchivedTab) -> Result<LiveSessionTabRecord> {
        let record = {
            let mut known = self.known.borrow_mut();
            let dormant = known.dormant.shift_remove(session_id).unwrap_or_default();
            known.pins.shift_remove(session_id);
            known.saved.shift_remove(session_id);
            let record = known.with_meta(LiveSessionTabRecord {
                id: session_id.to_owned(),
                agent: live.agent.or(dormant.agent),
                cwd: live.cwd.or(dormant.cwd),
                title: live.title.or(dormant.title),
                updated_at: dormant.updated_at.or_else(|| Some(now())),
                archived_at: Some(now()),
                ..LiveSessionTabRecord::default()
            });
            known.archived.insert(session_id.to_owned(), record.clone());
            record
        };
        self.write(&record)?;
        Ok(record)
    }

    pub fn unarchive(&self, session_id: &str) -> Result<bool> {
        let Some(record) = self.known.borrow_mut().archived.shift_remove(session_id) else { return Ok(false) };
        let record = LiveSessionTabRecord { archived_at: None, ..record };
        self.known.borrow_mut().dormant.insert(session_id.to_owned(), record.clone());
        self.write(&record)?;
        Ok(true)
    }
}
