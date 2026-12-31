use feature_meetings::meeting_schema;
use indexmap::IndexMap;
use jskit::{Result, bail, err, json, text};
use server_data::{ClusterOptions, PostgresCluster, cluster_directory, find_postgres, has_cluster, missing_postgres_message, process_env, support_directory};
use shared_protocol::integration_settings_schema;
use zodlite::Schema;

const SETTING: &str = "setting";
const INTEGRATION_SETTINGS: &str = "integration-settings";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entity {
    pub kind: String,
    pub id: String,
    pub doc: String,
}

#[derive(Default)]
struct Tally {
    total: i64,
    failed: i64,
    reasons: IndexMap<String, i64>,
}

pub fn command(_args: Vec<String>) -> Result<i32> {
    for line in check(&entities(&support_directory())?)? {
        println!("{line}");
    }
    Ok(0)
}

pub fn entities(home: &str) -> Result<Vec<Entity>> {
    let data = cluster_directory(home);
    if !has_cluster(&data) {
        bail!("개발용 데이터베이스가 없습니다: {data} — cargo xtask seed-dev-data 로 먼저 복사하십시오");
    }
    let distribution = find_postgres(home, &process_env()).ok_or_else(|| err!("{}", missing_postgres_message(home)))?;
    let cluster = PostgresCluster::start(ClusterOptions::new(distribution, data))?;
    let read = read_entities(&cluster);
    if !cluster.adopted() {
        cluster.stop_and_wait(None);
    }
    read
}

fn read_entities(cluster: &PostgresCluster) -> Result<Vec<Entity>> {
    let db = cluster.connect(None, Some("soguem-check"))?;
    let rows = db.query("SELECT kind, id, doc FROM public.entities", &[]);
    db.close();
    Ok(rows?.iter().map(|row| Entity { kind: row.text("kind"), id: row.text("id"), doc: row.text("doc") }).collect())
}

pub fn check(rows: &[Entity]) -> Result<Vec<String>> {
    let schemas: IndexMap<&str, Schema> = [("meeting", meeting_schema())].into_iter().collect();
    let settings = integration_settings_schema();
    let mut summary: IndexMap<&str, Tally> = IndexMap::new();
    for row in rows {
        let tally = summary.entry(&row.kind).or_default();
        tally.total += 1;
        let schema = if row.kind == SETTING && row.id == INTEGRATION_SETTINGS { Some(&settings) } else { schemas.get(row.kind.as_str()) };
        let Some(schema) = schema else { continue };
        let doc = json::parse(&row.doc).ok_or_else(|| err!("{} {} 의 JSON 을 읽지 못했습니다", row.kind, row.id))?;
        let Err(error) = schema.parse(&doc) else { continue };
        tally.failed += 1;
        let issue = &error.issues[0];
        *tally.reasons.entry(format!("{}: {}", issue.at(), issue.message)).or_default() += 1;
    }
    summary.sort_by(|left, _, right, _| text::compare(left, right));
    let lines = summary.iter().flat_map(|(kind, tally)| {
        let checked = schemas.contains_key(kind) || *kind == SETTING;
        let note = if checked { format!(" (실패 {})", tally.failed) } else { " (스키마 없음)".to_owned() };
        let reasons = tally.reasons.iter().map(|(reason, count)| format!("    {count}× {reason}"));
        std::iter::once(format!("{kind}: {}{note}", tally.total)).chain(reasons).collect::<Vec<_>>()
    });
    Ok(lines.collect())
}
