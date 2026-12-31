use std::path::Path;

use jskit::regex::RegexExt;
use jskit::{Result, num, re};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::retrieval::knowledge_index::{KeyedVector, KnowledgeIndex};
use crate::sys::{join, read_dir, remove_file};

pub const LEGACY_DERIVED_FILES: [&str; 2] = ["index.sqlite3", "knowledge-index.sqlite3"];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyDerivedResult {
    pub adopted: i64,
    pub removed: Vec<String>,
}

struct LegacyVectors {
    model: String,
    dim: i64,
    rows: Vec<KeyedVector>,
}

fn read_vectors(path: &str) -> Result<Option<LegacyVectors>> {
    let db = Connection::open(path)?;
    Ok(vectors_in(&db).unwrap_or(None))
}

fn vectors_in(db: &Connection) -> rusqlite::Result<Option<LegacyVectors>> {
    let mut meta = db.prepare("SELECT value FROM meta WHERE key = 'model'")?;
    let mut found = meta.query_map([], |row| row.get::<_, String>(0))?;
    let Some(value) = found.next().transpose()? else { return Ok(None) };
    let Some((model, dim)) = value.rsplit_once('#') else { return Ok(None) };
    let dim = num::parse(dim);
    if model.is_empty() || dim.fract() != 0.0 || !dim.is_finite() || dim <= 0.0 {
        return Ok(None);
    }
    let rows = db
        .prepare("SELECT key, embedding FROM vectors")?
        .query_map([], |row| {
            let (values, _) = row.get_ref(1)?.as_blob()?.as_chunks::<4>();
            Ok(KeyedVector { key: row.get(0)?, vector: values.iter().map(|value| f32::from_le_bytes(*value)).collect() })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Some(LegacyVectors { model: model.to_string(), dim: dim as i64, rows }))
}

pub fn adopt_legacy_derived(index: &KnowledgeIndex, home: &str) -> Result<LegacyDerivedResult> {
    let mut result = LegacyDerivedResult::default();
    if index.model()?.is_none() {
        for name in LEGACY_DERIVED_FILES {
            let path = join(&[home, name]);
            if !Path::new(&path).exists() {
                continue;
            }
            let Some(found) = read_vectors(&path)?.filter(|found| !found.rows.is_empty()) else { continue };
            result.adopted = index.adopt_vectors(&found.model, found.dim, &found.rows)?;
            break;
        }
    }
    let Ok(names) = read_dir(home) else { return Ok(result) };
    for name in names {
        let derived = LEGACY_DERIVED_FILES.iter().any(|file| name.strip_prefix(file).is_some_and(|rest| matches!(rest, "" | "-wal" | "-shm")));
        if !derived && !re!(r"^wiki-index(-[0-9a-f]+)?\.sqlite3(-wal|-shm)?$").test(&name) {
            continue;
        }
        remove_file(&join(&[home, &name]))?;
        result.removed.push(name);
    }
    Ok(result)
}
