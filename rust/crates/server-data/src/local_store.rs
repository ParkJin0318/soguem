use std::cell::{Cell, RefCell};
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use jskit::regex::RegexExt;
use jskit::{Result, Value, bail, json, re, time};
use serde::Serialize;
use serde::de::DeserializeOwned;
use shared_base::{t, to_iso};
use zodlite::Schema;

use crate::pg_params;
use crate::postgres::connection::{PgConnection, PgParameter, PgRow};
use crate::postgres::temporary::temporary_schema;

jskit::string_enum! {
    pub enum EntityKind {
        Meeting = "meeting",
        Setting = "setting",
        LiveSessionTab = "liveSessionTab",
        SessionWorktree = "sessionWorktree",
        SessionListView = "sessionListView",
        PermissionModeMemory = "permissionModeMemory",
        AgentConfigMemory = "agentConfigMemory",
        SessionAgentMemory = "sessionAgentMemory",
        AgentModelCatalog = "agentModelCatalog",
        GitRepository = "gitRepository",
        Addon = "addon",
        UsageLedger = "usageLedger",
        RemoteDevice = "remoteDevice",
        RemoteVapid = "remoteVapid",
        RemoteKey = "remoteKey",
        KnowledgeCollection = "knowledgeCollection",
    }

    pub enum Field { Status = "$.status", CreatedAt = "$.createdAt" }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Where {
    Equals { field: Field, equals: String },
    AtOrAfter { field: Field, at_or_after: i64 },
}

fn key_column(field: Field) -> &'static str {
    match field {
        Field::Status => "k_status",
        Field::CreatedAt => "k_created",
    }
}

pub fn document_value(document: &Value, path: &str) -> Option<String> {
    let mut value = document;
    for part in path.strip_prefix("$.").unwrap_or(path).split('.') {
        value = value.as_object()?.get(part)?;
    }
    let text = match value {
        Value::Null => return None,
        Value::Array(_) | Value::Object(_) => json::stringify(value),
        value => json::display(value),
    };
    Some(text.replace('\0', ""))
}

pub fn document_keys(document: &Value) -> Vec<Option<String>> {
    Field::ALL.iter().map(|field| document_value(document, field.as_str())).collect()
}

fn quote_identifier(name: &str) -> Result<String> {
    if !re!(r"^[a-z_][a-z0-9_]*\z").test(name) {
        bail!("{}", t!("Can't use this as a name: {name}", name = name));
    }
    Ok(format!("\"{name}\""))
}

pub fn entities_ddl(schema: &str) -> Result<String> {
    let schema = quote_identifier(schema)?;
    let table = format!("{schema}.entities");
    let columns = Field::ALL.iter().map(|field| format!("{} text", key_column(*field))).collect::<Vec<_>>().join(",\n      ");
    let indexes = Field::ALL
        .iter()
        .map(|field| key_column(*field))
        .map(|column| format!("CREATE INDEX IF NOT EXISTS entities_{column} ON {table} (kind, {column});"))
        .collect::<Vec<_>>()
        .join("\n");
    Ok(format!(
        "
    CREATE SCHEMA IF NOT EXISTS {schema};
    CREATE TABLE IF NOT EXISTS {table} (
      kind text NOT NULL,
      id text NOT NULL,
      doc json NOT NULL,
      updated_at text NOT NULL,
      seq bigint GENERATED ALWAYS AS IDENTITY,
      {columns},
      PRIMARY KEY (kind, id)
    );
    {indexes}
  "
    ))
}

pub fn upsert_sql(table: &str, rows: usize) -> String {
    let names: Vec<&str> = ["kind", "id", "doc", "updated_at"].into_iter().chain(Field::ALL.iter().map(|field| key_column(*field))).collect();
    let width = names.len();
    let values = (0..rows)
        .map(|row| format!("({})", (1..=width).map(|column| format!("${}", row * width + column)).collect::<Vec<_>>().join(", ")))
        .collect::<Vec<_>>()
        .join(", ");
    let updates = names[2..].iter().map(|name| format!("{name} = EXCLUDED.{name}")).collect::<Vec<_>>().join(", ");
    format!("INSERT INTO {table} ({}) VALUES {values} ON CONFLICT (kind, id) DO UPDATE SET {updates}", names.join(", "))
}

pub type OnDecodeFailure = Rc<dyn Fn(EntityKind, &str, &str)>;

pub struct LocalStore {
    pub connection: Rc<PgConnection>,
    table: String,
    write_versions: RefCell<IndexMap<String, i64>>,
    owned: bool,
    closed: Cell<bool>,
    on_decode_failure: RefCell<OnDecodeFailure>,
}

impl LocalStore {
    pub fn new(connection: Rc<PgConnection>) -> Result<Rc<LocalStore>> {
        Self::in_schema(connection, "public", true)
    }

    pub fn in_schema(connection: Rc<PgConnection>, schema: &str, owned: bool) -> Result<Rc<LocalStore>> {
        let table = format!("{}.entities", quote_identifier(schema)?);
        connection.script(&entities_ddl(schema)?)?;
        Ok(Rc::new(LocalStore {
            connection,
            table,
            write_versions: RefCell::default(),
            owned,
            closed: Cell::new(false),
            on_decode_failure: RefCell::new(Rc::new(|_, _, _| {})),
        }))
    }

    pub fn temporary() -> Result<Rc<LocalStore>> {
        let made = temporary_schema(Some("store"))?;
        Self::in_schema(made.connection, &made.schema, false)
    }

    pub fn set_on_decode_failure(&self, listener: impl Fn(EntityKind, &str, &str) + 'static) {
        self.on_decode_failure.replace(Rc::new(listener));
    }

    pub fn close(&self) {
        if !self.closed.replace(true) && self.owned {
            self.connection.close();
        }
    }

    pub fn upsert<T: Serialize + ?Sized>(&self, kind: EntityKind, value: &T) -> Result<()> {
        let document = json::to_value(value);
        let id = document.get("id").and_then(Value::as_str);
        let mut params = pg_params![kind.as_str(), id, json::stringify(&document), time::now_iso()].to_vec();
        params.extend(document_keys(&document).into_iter().map(PgParameter::from));
        self.connection.execute(&upsert_sql(&self.table, 1), &params)?;
        self.bump(kind, id.unwrap_or_default());
        Ok(())
    }

    pub fn mutate<T: Serialize + DeserializeOwned>(
        &self,
        kind: EntityKind,
        id: &str,
        schema: &Schema,
        apply: impl FnOnce(&mut T) -> bool,
    ) -> Result<Option<T>> {
        self.connection.transaction(|| {
            let sql = format!("SELECT id, doc FROM {} WHERE kind = $1 AND id = $2 FOR UPDATE", self.table);
            let row = self.connection.get(&sql, pg_params![kind.as_str(), id])?;
            let Some(mut value) = row.and_then(|row| self.decode::<T>(kind, &row, schema)) else { return Ok(None) };
            if !apply(&mut value) {
                return Ok(None);
            }
            self.upsert(kind, &value)?;
            Ok(Some(value))
        })
    }

    pub fn fetch<T: DeserializeOwned>(&self, kind: EntityKind, id: &str, schema: &Schema) -> Result<Option<T>> {
        let sql = format!("SELECT id, doc FROM {} WHERE kind = $1 AND id = $2", self.table);
        let row = self.connection.get(&sql, pg_params![kind.as_str(), id])?;
        Ok(row.and_then(|row| self.decode(kind, &row, schema)))
    }

    pub fn fetch_all<T: DeserializeOwned>(&self, kind: EntityKind, schema: &Schema, r#where: Option<&Where>) -> Result<Vec<T>> {
        let (clause, params) = condition(kind, r#where);
        let sql = format!("SELECT id, doc FROM {} WHERE kind = $1{clause} ORDER BY updated_at, seq", self.table);
        let rows = self.connection.query(&sql, &params)?;
        Ok(rows.iter().filter_map(|row| self.decode(kind, row, schema)).collect())
    }

    pub fn count(&self, kind: EntityKind, r#where: Option<&Where>) -> Result<i64> {
        let (clause, params) = condition(kind, r#where);
        let sql = format!("SELECT count(*) AS n FROM {} WHERE kind = $1{clause}", self.table);
        Ok(self.connection.get(&sql, &params)?.map_or(0, |row| row.int("n")))
    }

    pub fn stamps(&self, kind: EntityKind) -> Result<IndexMap<String, String>> {
        let rows = self.connection.query(&format!("SELECT id FROM {} WHERE kind = $1", self.table), pg_params![kind.as_str()])?;
        let versions = self.write_versions.borrow();
        let stamp = |id: &str| versions.get(&format!("{kind}:{id}")).copied().unwrap_or(0).to_string();
        Ok(rows.iter().map(|row| row.text("id")).map(|id| (id.clone(), stamp(&id))).collect())
    }

    pub fn delete_all(&self, kind: EntityKind, document_key: &str, not_in: &[String]) -> Result<i64> {
        let allowed: IndexSet<&str> = not_in.iter().map(String::as_str).collect();
        let rows = self.connection.query(&format!("SELECT id, doc FROM {} WHERE kind = $1", self.table), pg_params![kind.as_str()])?;
        let path = format!("$.{document_key}");
        let kept = |row: &PgRow| {
            json::parse(row.get("doc").unwrap_or_default())
                .and_then(|document| document_value(&document, &path))
                .is_some_and(|value| allowed.contains(value.as_str()))
        };
        let doomed: Vec<String> = rows.iter().filter(|row| !kept(row)).map(|row| row.text("id")).collect();
        for id in &doomed {
            self.delete(kind, id)?;
        }
        Ok(doomed.len() as i64)
    }

    pub fn delete_by_id_prefix(&self, kind: EntityKind, prefix: &str) -> Result<i64> {
        if prefix.is_empty() {
            return Ok(0);
        }
        let sql = format!("SELECT id FROM {} WHERE kind = $1 AND starts_with(id, $2)", self.table);
        let rows = self.connection.query(&sql, pg_params![kind.as_str(), prefix])?;
        for row in &rows {
            self.delete(kind, row.get("id").unwrap_or_default())?;
        }
        Ok(rows.len() as i64)
    }

    pub fn delete(&self, kind: EntityKind, id: &str) -> Result<()> {
        self.connection.execute(&format!("DELETE FROM {} WHERE kind = $1 AND id = $2", self.table), pg_params![kind.as_str(), id])?;
        self.bump(kind, id);
        Ok(())
    }

    fn bump(&self, kind: EntityKind, id: &str) {
        *self.write_versions.borrow_mut().entry(format!("{kind}:{id}")).or_insert(0) += 1;
    }

    fn decode<T: DeserializeOwned>(&self, kind: EntityKind, row: &PgRow, schema: &Schema) -> Option<T> {
        let failed = |reason: &str| {
            let listener = self.on_decode_failure.borrow().clone();
            listener(kind, row.get("id").unwrap_or_default(), reason);
        };
        let Some(raw) = json::parse(row.get("doc").unwrap_or_default()) else {
            failed("JSON 이 아닙니다");
            return None;
        };
        match schema.decode::<T>(&raw) {
            Ok(value) => Some(value),
            Err(error) => {
                failed(&error.issues.first().map_or_else(|| "스키마 불일치".to_owned(), |issue| format!("{}: {}", issue.at(), issue.message)));
                None
            }
        }
    }
}

fn condition(kind: EntityKind, r#where: Option<&Where>) -> (String, Vec<PgParameter>) {
    let mut params = vec![PgParameter::from(kind.as_str())];
    let clause = match r#where {
        None => String::new(),
        Some(Where::Equals { field, equals }) => {
            params.push(equals.into());
            format!(" AND {} = $2", key_column(*field))
        }
        Some(Where::AtOrAfter { field, at_or_after }) => {
            params.push(to_iso(*at_or_after).into());
            format!(" AND {} >= $2", key_column(*field))
        }
    };
    (clause, params)
}
