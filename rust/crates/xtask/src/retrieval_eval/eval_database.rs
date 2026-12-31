use std::rc::Rc;

use jskit::{Result, err};
use server_data::sys::join;
use server_data::{
    ClusterOptions, KnowledgeIndex, PgConnection, PgParameter, PostgresCluster, StopMode, find_postgres, missing_postgres_message, process_env,
    support_directory,
};

pub struct EvalDatabase {
    cluster: PostgresCluster,
    pub connection: Rc<PgConnection>,
}

impl EvalDatabase {
    pub fn open(results: &str) -> Result<Self> {
        let home = support_directory();
        let distribution = find_postgres(&home, &process_env()).ok_or_else(|| err!("{}", missing_postgres_message(&home)))?;
        std::fs::create_dir_all(results)?;
        let cluster = PostgresCluster::start(ClusterOptions {
            log_path: Some(join(&[results, "postgres.log"])),
            durable: Some(false),
            follow_parent: Some(true),
            ..ClusterOptions::new(distribution, join(&[results, "postgres"]))
        })?;
        let connection = cluster.connect(None, Some("soguem-eval"))?;
        Ok(EvalDatabase { cluster, connection })
    }

    pub fn index(&self, name: &str) -> Result<Rc<KnowledgeIndex>> {
        KnowledgeIndex::open(&self.connection, Some(name))
    }

    pub fn drop_index(&self, name: &str) -> Result<()> {
        self.connection.script(&format!("DROP SCHEMA IF EXISTS \"{name}\" CASCADE;"))
    }

    pub fn has_index(&self, name: &str) -> Result<bool> {
        let found = self.connection.get("SELECT 1 AS present FROM pg_namespace WHERE nspname = $1", &[PgParameter::from(name)])?;
        Ok(found.is_some())
    }

    pub fn restore(&self, dump: &str) -> Result<()> {
        self.cluster.restore_from(dump)
    }
}

impl Drop for EvalDatabase {
    fn drop(&mut self) {
        self.connection.close();
        self.cluster.stop(StopMode::Fast);
    }
}
