use std::rc::Rc;

use jskit::regex::RegexExt;
use jskit::{Result, bail, json, re, text};
use serde::{Deserialize, Serialize};
use shared_base::t;

use crate::js_space::words;
use crate::pg_params;
use crate::postgres::connection::PgConnection;
use crate::retrieval::lexical::{bigrams, bm25_query};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiPageRow {
    pub path: String,
    pub mtime: f64,
    pub size: i64,
    pub title: String,
    pub links: Vec<String>,
    pub wikilinks: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiSearchRow {
    pub path: String,
    pub title: String,
    pub snippet: String,
    pub score: f64,
}

#[derive(Clone)]
pub struct WikiCacheTarget {
    pub connection: Rc<PgConnection>,
    pub schema: Option<String>,
}

pub const WIKI_SCHEMA: &str = "wiki";

const SCHEMA_VERSION: i64 = 4;
const SNIPPET_RADIUS: usize = 60;

fn quote(name: &str) -> Result<String> {
    if !re!("^[a-z_][a-z0-9_]*$").test(name) {
        bail!("{}", t!("Can't use this as a name: {name}", name = name));
    }
    Ok(format!("\"{name}\""))
}

pub struct WikiStore {
    db: Rc<PgConnection>,
    vault: String,
    schema_name: String,
    s: String,
    pages: String,
    pages_name: String,
}

impl WikiStore {
    pub fn new(db: Rc<PgConnection>, vault: Option<&str>, schema: Option<&str>) -> Result<WikiStore> {
        let vault = vault.unwrap_or("default");
        let schema = schema.unwrap_or(WIKI_SCHEMA);
        if !re!("^[0-9a-z]+$").test(vault) {
            bail!("{}", t!("The vault key can't be a table name: {vault}", vault = vault));
        }
        let s = quote(schema)?;
        let pages_name = format!("pages_{vault}");
        let pages = format!("{s}.{}", quote(&pages_name)?);
        let store = WikiStore { db, vault: vault.to_owned(), schema_name: schema.to_owned(), s, pages, pages_name };
        store.prepare()?;
        Ok(store)
    }

    fn prepare(&self) -> Result<()> {
        let WikiStore { db, s, pages, pages_name, .. } = self;
        db.script(&format!("CREATE SCHEMA IF NOT EXISTS {s}; CREATE TABLE IF NOT EXISTS {s}.meta (vault text PRIMARY KEY, version integer NOT NULL);"))?;
        self.drop_other_vaults()?;
        if self.stored_version()? != SCHEMA_VERSION {
            db.script(&format!("DROP TABLE IF EXISTS {pages} CASCADE;"))?;
        }
        let index = |column: &str| -> Result<String> {
            let name = quote(&format!("{pages_name}_{column}"))?;
            Ok(format!("CREATE INDEX IF NOT EXISTS {name} ON {pages} USING bm25({column}_tokens) WITH (text_config = 'simple');"))
        };
        db.script(&format!(
            "
      CREATE TABLE IF NOT EXISTS {pages} (
        path text PRIMARY KEY,
        mtime double precision NOT NULL,
        size bigint NOT NULL,
        title text NOT NULL,
        links_json text NOT NULL,
        wikilinks_json text NOT NULL,
        body text NOT NULL DEFAULT '',
        title_tokens text NOT NULL DEFAULT '',
        headings_tokens text NOT NULL DEFAULT '',
        body_tokens text NOT NULL DEFAULT ''
      );
      {}
      {}
      {}
    ",
            index("title")?,
            index("headings")?,
            index("body")?,
        ))?;
        db.execute(
            &format!("INSERT INTO {s}.meta (vault, version) VALUES ($1, $2) ON CONFLICT (vault) DO UPDATE SET version = EXCLUDED.version"),
            pg_params![&self.vault, SCHEMA_VERSION],
        )?;
        Ok(())
    }

    pub fn close(&self) {}

    fn stored_version(&self) -> Result<i64> {
        let row = self.db.get(&format!("SELECT version FROM {}.meta WHERE vault = $1", self.s), pg_params![&self.vault])?;
        Ok(row.map_or(-1, |row| row.int("version")))
    }

    fn drop_other_vaults(&self) -> Result<()> {
        let rows = self.db.query(
            "SELECT tablename AS name FROM pg_tables WHERE schemaname = $1 AND tablename LIKE 'pages\\_%' AND tablename <> $2",
            pg_params![&self.schema_name, &self.pages_name],
        )?;
        for row in rows {
            self.db.script(&format!("DROP TABLE IF EXISTS {}.{} CASCADE;", self.s, quote(&row.text("name"))?))?;
        }
        self.db.execute(&format!("DELETE FROM {}.meta WHERE vault <> $1", self.s), pg_params![&self.vault])?;
        Ok(())
    }

    pub fn load_all(&self) -> Vec<WikiPageRow> {
        let statement = format!("SELECT path, mtime, size, title, links_json, wikilinks_json FROM {}", self.pages);
        let Ok(rows) = self.db.query(&statement, &[]) else { return Vec::new() };
        let page = |row: crate::postgres::connection::PgRow| WikiPageRow {
            path: row.text("path"),
            mtime: row.number("mtime"),
            size: row.int("size"),
            title: row.text("title"),
            links: decode_list(&row.text("links_json")),
            wikilinks: decode_list(&row.text("wikilinks_json")),
        };
        rows.into_iter().map(page).collect()
    }

    pub fn batch(&self, work: impl FnOnce() -> Result<()>) -> Result<()> {
        self.db.transaction(work)
    }

    pub fn upsert(&self, row: &WikiPageRow, headings: &str, body: &str) -> Result<()> {
        let tokens = |text: &str| bigrams(text).join(" ");
        self.db.transaction(|| {
            self.db.execute(
                &format!(
                    "INSERT INTO {} (path, mtime, size, title, links_json, wikilinks_json, body, title_tokens, headings_tokens, body_tokens)
       VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
       ON CONFLICT (path) DO UPDATE SET mtime = EXCLUDED.mtime, size = EXCLUDED.size, title = EXCLUDED.title,
         links_json = EXCLUDED.links_json, wikilinks_json = EXCLUDED.wikilinks_json, body = EXCLUDED.body,
         title_tokens = EXCLUDED.title_tokens, headings_tokens = EXCLUDED.headings_tokens, body_tokens = EXCLUDED.body_tokens",
                    self.pages
                ),
                pg_params![
                    &row.path,
                    row.mtime,
                    row.size,
                    &row.title,
                    json::stringify(&row.links),
                    json::stringify(&row.wikilinks),
                    body,
                    tokens(&row.title),
                    tokens(headings),
                    tokens(body),
                ],
            )
        })?;
        Ok(())
    }

    pub fn delete(&self, path: &str) -> Result<()> {
        self.db.execute(&format!("DELETE FROM {} WHERE path = $1", self.pages), pg_params![path])?;
        Ok(())
    }

    pub fn search(&self, query: &str, limit: i64) -> Vec<WikiSearchRow> {
        let tokens = bm25_query(query);
        if tokens.is_empty() {
            return Vec::new();
        }
        let index = |column: &str| format!("to_bm25query($1, '{}.{}_{column}')", self.schema_name, self.pages_name);
        let statement = format!(
            "SELECT path, title, body, score FROM (
           SELECT path, title, body,
             10 * (title_tokens <@> {}) + 4 * (headings_tokens <@> {}) + (body_tokens <@> {}) AS score
           FROM {}
         ) scored WHERE score < 0 ORDER BY score, path LIMIT $2",
            index("title"),
            index("headings"),
            index("body"),
            self.pages
        );
        let Ok(rows) = self.db.query(&statement, pg_params![tokens, limit]) else { return Vec::new() };
        let hit = |row: crate::postgres::connection::PgRow| WikiSearchRow {
            snippet: snippet_of(&row.text("body"), query),
            path: row.text("path"),
            title: row.text("title"),
            score: -row.number("score"),
        };
        rows.into_iter().map(hit).collect()
    }
}

fn snippet_of(body: &str, query: &str) -> String {
    let flat = body.replace('\n', " ");
    let lower = flat.to_lowercase();
    let needles = query.to_lowercase();
    let at = words(&needles)
        .map(|word| re!(r"[^\p{L}\p{N}]").replace_all(word, "").into_owned())
        .filter(|word| !word.is_empty())
        .filter_map(|word| lower.find(&word))
        .min();
    let letters: Vec<char> = flat.chars().collect();
    let Some(at) = at.filter(|_| text::len(&lower) == text::len(&flat)) else {
        return letters.iter().take(SNIPPET_RADIUS * 2).collect();
    };
    let start = flat[..text::byte_at(&flat, text::units_at(&lower, at))].chars().count();
    let (from, to) = (start.saturating_sub(SNIPPET_RADIUS), start + SNIPPET_RADIUS);
    let mut out = String::new();
    if from > 0 {
        out.push('…');
    }
    out.extend(&letters[from..to.min(letters.len())]);
    if to < letters.len() {
        out.push('…');
    }
    out
}

fn decode_list(json: &str) -> Vec<String> {
    serde_json::from_str(json).unwrap_or_default()
}
