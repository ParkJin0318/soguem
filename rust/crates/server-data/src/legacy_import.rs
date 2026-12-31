use indexmap::IndexMap;
use jskit::regex::RegexExt;
use jskit::{Result, bail, json, re, time};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::json;
use shared_base::t;

use crate::local_store::{document_keys, upsert_sql};
use crate::pg_params;
use crate::postgres::connection::{PgConnection, PgParameter};
use crate::sys::{exists, join, rename};

pub const LEGACY_DATABASE_FILE: &str = "soguem.sqlite3";
const MIGRATION: &str = "legacy-sqlite";
const BATCH: usize = 200;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum LegacyImportResult {
    Absent,
    Imported { rows: i64, rejected: i64, by_kind: IndexMap<String, i64>, renamed_to: String },
    Cleaned { renamed_to: String },
    Skipped { reason: String },
}

fn ensure_tables(db: &PgConnection) -> Result<()> {
    db.script(
        "
    CREATE TABLE IF NOT EXISTS public.migrations (name text PRIMARY KEY, at text NOT NULL, detail json NOT NULL);
    CREATE TABLE IF NOT EXISTS public.legacy_rejects (kind text NOT NULL, id text NOT NULL, raw text NOT NULL, updated_at text NOT NULL, PRIMARY KEY (kind, id));
  ",
    )
}

fn rename_legacy(home: &str) -> Result<String> {
    let stamp = re!(r"\.[0-9]+Z$").replace_with(&time::now_iso().replace(['-', ':'], ""), |_| "Z".to_owned());
    let target = format!("{LEGACY_DATABASE_FILE}.migrated-{stamp}");
    for suffix in ["", "-wal", "-shm"] {
        let from = join(&[home, &format!("{LEGACY_DATABASE_FILE}{suffix}")]);
        if exists(&from) {
            rename(&from, &join(&[home, &format!("{target}{suffix}")]))?;
        }
    }
    Ok(join(&[home, &target]))
}

struct LegacyRow {
    kind: String,
    id: String,
    json: String,
    updated_at: String,
}

fn cell(row: &Row, index: usize) -> rusqlite::Result<String> {
    match row.get_ref(index)? {
        ValueRef::Text(text) => Ok(String::from_utf8_lossy(text).into_owned()),
        ValueRef::Blob(bytes) => Ok(bytes.iter().map(u8::to_string).collect::<Vec<_>>().join(",")),
        _ => row.get(index),
    }
}

fn legacy_rows(path: &str) -> Result<Vec<LegacyRow>> {
    let sqlite = Connection::open(path)?;
    let table = sqlite.query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'entities'", [], |_| Ok(())).optional()?;
    if table.is_none() {
        return Ok(Vec::new());
    }
    let mut statement = sqlite.prepare("SELECT kind, id, json, updated_at FROM entities ORDER BY rowid")?;
    let rows = statement.query_map([], |row| Ok(LegacyRow { kind: cell(row, 0)?, id: cell(row, 1)?, json: cell(row, 2)?, updated_at: cell(row, 3)? }))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn import_legacy_store(db: &PgConnection, home: &str) -> Result<LegacyImportResult> {
    import_legacy_store_into(db, home, "public.entities")
}

pub fn import_legacy_store_into(db: &PgConnection, home: &str, table: &str) -> Result<LegacyImportResult> {
    let path = join(&[home, LEGACY_DATABASE_FILE]);
    if !exists(&path) {
        return Ok(LegacyImportResult::Absent);
    }
    ensure_tables(db)?;
    if db.get("SELECT 1 AS done FROM public.migrations WHERE name = $1", pg_params![MIGRATION])?.is_some() {
        return Ok(LegacyImportResult::Cleaned { renamed_to: rename_legacy(home)? });
    }
    let present = db.get(&format!("SELECT count(*) AS n FROM {table}"), &[])?.map_or(0, |row| row.int("n"));
    if present > 0 {
        return Ok(LegacyImportResult::Skipped {
            reason: format!("Postgres 의 entities 에 이미 {present}행이 있어 {path} 를 옮기지 않았습니다")
        });
    }
    let rows = legacy_rows(&path)?;
    let mut by_kind: IndexMap<String, i64> = IndexMap::new();
    let mut accepted = Vec::new();
    let mut rejected = Vec::new();
    for row in &rows {
        *by_kind.entry(row.kind.clone()).or_insert(0) += 1;
        match json::parse(&row.json) {
            Some(document) => accepted.push((row, document_keys(&document))),
            None => rejected.push(row),
        }
    }
    let (total, refused) = (rows.len() as i64, rejected.len() as i64);
    db.transaction(|| {
        for batch in accepted.chunks(BATCH) {
            let mut params = Vec::new();
            for (row, keys) in batch {
                params.extend_from_slice(pg_params![&row.kind, &row.id, &row.json, &row.updated_at]);
                params.extend(keys.iter().map(PgParameter::from));
            }
            db.execute(&upsert_sql(table, batch.len()), &params)?;
        }
        for row in &rejected {
            db.execute(
                "INSERT INTO public.legacy_rejects (kind, id, raw, updated_at) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
                pg_params![&row.kind, &row.id, &row.json, &row.updated_at],
            )?;
        }
        let counted = db.query(&format!("SELECT kind, count(*) AS n FROM {table} GROUP BY kind"), &[])?;
        let mut stored: IndexMap<String, i64> = counted.iter().map(|row| (row.text("kind"), row.int("n"))).collect();
        for row in &rejected {
            *stored.entry(row.kind.clone()).or_insert(0) += 1;
        }
        for (kind, n) in &by_kind {
            let found = stored.get(kind).copied().unwrap_or(0);
            if found != *n {
                bail!(
                    "{}",
                    t!("The number of moved {kind} rows doesn't match (SQLite {n}, Postgres {kind2}). Rolled back.", kind = kind, n = n, kind2 = found)
                );
            }
        }
        let detail = json!({ "source": path, "rows": total, "rejected": refused, "byKind": by_kind });
        db.execute("INSERT INTO public.migrations (name, at, detail) VALUES ($1, $2, $3)", pg_params![MIGRATION, time::now_iso(), json::stringify(&detail)])?;
        Ok(())
    })?;
    Ok(LegacyImportResult::Imported { rows: total, rejected: refused, by_kind, renamed_to: rename_legacy(home)? })
}
