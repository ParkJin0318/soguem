use std::rc::Rc;

use agent_drivers::{AgentKind, CatalogEntry, LEGACY_AGENT_KIND, SessionConfigChoice, canonical_mode_id};
use jskit::{Result, value};
use serde::{Deserialize, Serialize};
use server_data::{EntityKind, LocalStore, main_repository_root};
use shared_base::now;
use shared_session::SESSION_MODE;
use zodlite::{Schema, array, enumeration, number, object, shape, string};

const MODE_KIND: EntityKind = EntityKind::PermissionModeMemory;
const CONFIG_KIND: EntityKind = EntityKind::AgentConfigMemory;
const AGENT_KIND: EntityKind = EntityKind::SessionAgentMemory;
const CATALOG_KIND: EntityKind = EntityKind::AgentModelCatalog;
const LAST_AGENT_ID: &str = "last";

#[derive(Deserialize)]
struct RememberedMode {
    mode: String,
}

fn remembered_mode_schema() -> Schema {
    object(shape! { "id": string(), "mode": string(), "updatedAt": string().optional() })
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentConfigMemory {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

fn remembered_config_schema() -> Schema {
    object(shape! { "id": string(), "model": string().optional(), "effort": string().optional(), "updatedAt": string().optional() })
}

#[derive(Deserialize)]
struct RememberedAgent {
    agent: AgentKind,
}

fn remembered_agent_schema() -> Schema {
    object(shape! { "id": string(), "agent": enumeration(AgentKind::ALL), "updatedAt": string().optional() })
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogRow {
    id: AgentKind,
    models: Vec<SessionConfigChoice>,
    probed_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    default_model: Option<String>,
}

fn catalog_schema() -> Schema {
    object(shape! {
        "id": enumeration(AgentKind::ALL),
        "models": array(object(shape! { "value": string(), "name": string(), "description": string().optional() })),
        "defaultModel": string().optional(),
        "probedAt": number(),
    })
}

pub struct PermissionModeMemory {
    store: Rc<LocalStore>,
}

impl PermissionModeMemory {
    pub fn new(store: Rc<LocalStore>) -> Self {
        PermissionModeMemory { store }
    }

    pub fn key(directory: &str, worktree_of: Option<&str>, agent: AgentKind) -> String {
        let directory = worktree_of.unwrap_or(directory);
        let root = main_repository_root(directory).unwrap_or_else(|| directory.to_owned());
        if agent == LEGACY_AGENT_KIND { root } else { format!("{agent}:{root}") }
    }

    fn stored_mode(&self, key: &str) -> Result<Option<String>> {
        let stored: Option<RememberedMode> = self.store.fetch(MODE_KIND, key, &remembered_mode_schema())?;
        Ok(stored.map(|stored| stored.mode))
    }

    pub fn mode(&self, key: &str) -> Result<Option<String>> {
        let stored = self.stored_mode(key)?.filter(|mode| mode != SESSION_MODE.plan);
        Ok(stored.map(|mode| canonical_mode_id(&mode).to_owned()))
    }

    pub fn remember(&self, key: &str, mode: &str) -> Result<()> {
        if mode == SESSION_MODE.plan || mode.is_empty() || self.stored_mode(key)?.as_deref() == Some(mode) {
            return Ok(());
        }
        self.store.upsert(MODE_KIND, &value!({ "id": key, "mode": mode, "updatedAt": now() }))
    }

    pub fn config(&self, agent: AgentKind) -> Result<AgentConfigMemory> {
        let stored = self.store.fetch(CONFIG_KIND, agent.as_str(), &remembered_config_schema())?;
        Ok(stored.unwrap_or_default())
    }

    pub fn remember_config(&self, agent: AgentKind, change: AgentConfigMemory) -> Result<()> {
        let current = self.config(agent)?;
        let next = AgentConfigMemory { model: change.model.or_else(|| current.model.clone()), effort: change.effort.or_else(|| current.effort.clone()) };
        if current == next {
            return Ok(());
        }
        let mut row = value!({ "id": agent });
        if let Some(model) = &next.model {
            row["model"] = value!(model);
        }
        if let Some(effort) = &next.effort {
            row["effort"] = value!(effort);
        }
        row["updatedAt"] = value!(now());
        self.store.upsert(CONFIG_KIND, &row)
    }

    pub fn last_agent(&self) -> Result<Option<AgentKind>> {
        let stored: Option<RememberedAgent> = self.store.fetch(AGENT_KIND, LAST_AGENT_ID, &remembered_agent_schema())?;
        Ok(stored.map(|stored| stored.agent))
    }

    pub fn remember_agent(&self, agent: AgentKind) -> Result<()> {
        if self.last_agent()? == Some(agent) {
            return Ok(());
        }
        self.store.upsert(AGENT_KIND, &value!({ "id": LAST_AGENT_ID, "agent": agent, "updatedAt": now() }))
    }

    pub fn catalog(&self) -> Result<Vec<CatalogEntry>> {
        let rows: Vec<CatalogRow> = self.store.fetch_all(CATALOG_KIND, &catalog_schema(), None)?;
        Ok(rows
            .into_iter()
            .map(|row| CatalogEntry { agent: row.id, models: row.models, default_model: row.default_model, updated_at: row.probed_at })
            .collect())
    }

    pub fn remember_catalog(&self, entry: &CatalogEntry) -> Result<()> {
        let row = CatalogRow { id: entry.agent, models: entry.models.clone(), probed_at: entry.updated_at, default_model: entry.default_model.clone() };
        self.store.upsert(CATALOG_KIND, &row)
    }
}
