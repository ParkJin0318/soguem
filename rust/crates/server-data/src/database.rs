use std::rc::Rc;

use indexmap::IndexMap;
use jskit::Result;

use crate::legacy_import::{LegacyImportResult, import_legacy_store};
use crate::local_store::LocalStore;
use crate::postgres::cluster::{ClusterOptions, PostgresCluster, StopMode, cluster_directory};
use crate::postgres::connection::PgError;
use crate::postgres::distribution::{find_postgres, missing_postgres_message, prune_distributions};
use crate::sys::join;

pub struct OpenedDatabase {
    pub cluster: Rc<PostgresCluster>,
    pub store: Rc<LocalStore>,
    pub legacy: LegacyImportResult,
}

pub fn postgres_log_path(home: &str) -> String {
    join(&[home, "logs", "postgres.log"])
}

pub fn open_database(home: &str, env: &IndexMap<String, String>) -> Result<OpenedDatabase> {
    let Some(distribution) = find_postgres(home, env) else {
        return Err(PgError::new(missing_postgres_message(home)).into());
    };
    let prefix = distribution.prefix.clone();
    let key = distribution.key.clone();
    let mut options = ClusterOptions::new(distribution, cluster_directory(home));
    options.log_path = Some(postgres_log_path(home));
    let cluster = Rc::new(PostgresCluster::start(options)?);
    let mut opened: Option<Rc<LocalStore>> = None;
    let mut open = || -> Result<OpenedDatabase> {
        let store = LocalStore::new(cluster.connect(None, Some("soguem-server"))?)?;
        opened = Some(store.clone());
        let legacy = import_legacy_store(&store.connection, home)?;
        if prefix.starts_with(&join(&[home, "postgres"])) {
            prune_distributions(home, &key)?;
        }
        Ok(OpenedDatabase { cluster: cluster.clone(), store, legacy })
    };
    let result = open();
    if result.is_err() {
        if let Some(store) = opened {
            store.close();
        }
        cluster.stop(StopMode::Fast);
    }
    result
}

pub fn describe_legacy_import(result: &LegacyImportResult) -> Option<String> {
    match result {
        LegacyImportResult::Absent => None,
        LegacyImportResult::Imported { rows, rejected, renamed_to, .. } => {
            Some(format!("예전 SQLite 원본을 Postgres 로 옮겼습니다: {rows}행(JSON 아님 {rejected}) — 원본은 {renamed_to} 에 둡니다"))
        }
        LegacyImportResult::Cleaned { renamed_to } => Some(format!("옮긴 뒤 남은 SQLite 원본의 이름을 바꿨습니다: {renamed_to}")),
        LegacyImportResult::Skipped { reason } => Some(reason.clone()),
    }
}
