use std::fs;
use std::path::Path;

use indexmap::IndexMap;
use jskit::Result;
use shared_base::t;

use crate::sys::{copy_file, homedir, join, lstat, mkdir_all, read_dir, read_link, remove, rename, symlink, system_error};

pub struct PostgresBuild {
    pub postgres: &'static str,
    pub pgvector: &'static str,
    pub textsearch: &'static str,
}

pub const POSTGRES_BUILD: PostgresBuild = PostgresBuild { postgres: "18.7", pgvector: "0.8.7", textsearch: "1.5.1" };

pub const POSTGRES_MAJOR: &str = "18";

pub fn postgres_arch(arch: Option<&str>) -> String {
    match arch.unwrap_or(if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" }) {
        "x64" => "x86_64",
        other => other,
    }
    .to_string()
}

pub fn postgres_key(arch: Option<&str>) -> String {
    format!("pg{}-vector{}-textsearch{}-{}", POSTGRES_BUILD.postgres, POSTGRES_BUILD.pgvector, POSTGRES_BUILD.textsearch, postgres_arch(arch))
}

#[derive(Clone, Debug, PartialEq)]
pub struct PostgresDistribution {
    pub prefix: String,
    pub key: String,
    pub libpq: String,
}

impl PostgresDistribution {
    pub fn bin(&self, name: &str) -> String {
        join(&[&self.prefix, "bin", name])
    }
}

pub fn distribution_at(prefix: &str) -> PostgresDistribution {
    let key = fs::read_to_string(join(&[prefix, ".key"])).map(|text| text.trim().to_string()).unwrap_or_default();
    PostgresDistribution {
        prefix: prefix.to_string(),
        key: if key.is_empty() { postgres_key(None) } else { key },
        libpq: join(&[prefix, "lib", "libpq.5.dylib"]),
    }
}

fn complete(prefix: &str) -> bool {
    [join(&[prefix, ".complete"]), join(&[prefix, "bin", "postgres"]), join(&[prefix, "lib", "libpq.5.dylib"])].iter().all(|path| Path::new(path).exists())
}

pub fn build_cache_directory() -> String {
    join(&[&homedir(), "Library", "Caches", "soguem", "postgres"])
}

pub fn installed_directory(home: &str) -> String {
    join(&[home, "postgres"])
}

pub fn process_env() -> IndexMap<String, String> {
    std::env::vars_os().map(|(key, value)| (key.to_string_lossy().into_owned(), value.to_string_lossy().into_owned())).collect()
}

pub fn find_postgres(home: &str, env: &IndexMap<String, String>) -> Option<PostgresDistribution> {
    if let Some(given) = env.get("SOGUEM_POSTGRES").filter(|given| !given.is_empty()) {
        return complete(given).then(|| distribution_at(given));
    }
    [installed_directory(home), build_cache_directory()]
        .iter()
        .map(|directory| join(&[directory, &postgres_key(None)]))
        .find(|prefix| complete(prefix))
        .map(|prefix| distribution_at(&prefix))
}

pub fn missing_postgres_message(home: &str) -> String {
    t!(
        "The PostgreSQL build ({postgresKey}) is missing. Install it from the app bundle ({home}) or build it in the repo with scripts/build-postgres.sh.",
        postgresKey = postgres_key(None),
        home = join(&[&installed_directory(home), &postgres_key(None)])
    )
}

pub fn install_postgres(source: &str, home: &str) -> Result<Option<String>> {
    if !complete(source) {
        return Ok(None);
    }
    let key = distribution_at(source).key;
    let directory = installed_directory(home);
    let target = join(&[&directory, &key]);
    if complete(&target) {
        return Ok(Some(target));
    }
    let staging = format!("{target}.installing.{}", std::process::id());
    remove(&staging)?;
    mkdir_all(&directory)?;
    copy_tree(source, &staging)?;
    remove(&target)?;
    rename(&staging, &target)?;
    Ok(Some(target))
}

pub fn prune_distributions(home: &str, keep: &str) -> Result<Vec<String>> {
    let directory = installed_directory(home);
    let Ok(names) = read_dir(&directory) else { return Ok(Vec::new()) };
    let mut removed = Vec::new();
    for name in names {
        let path = join(&[&directory, &name]);
        if name == keep || path == keep {
            continue;
        }
        remove(&path)?;
        removed.push(name);
    }
    Ok(removed)
}

fn copy_tree(source: &str, target: &str) -> Result<()> {
    let found = lstat(source)?;
    if found.is_symlink() {
        return symlink(&read_link(source)?, target);
    }
    if !found.is_dir() {
        return copy_file(source, target);
    }
    mkdir_all(target)?;
    for name in read_dir(source)? {
        copy_tree(&join(&[source, &name]), &join(&[target, &name]))?;
    }
    fs::set_permissions(target, found.permissions()).map_err(|error| system_error(&error, "chmod", &format!("'{target}'")))?;
    Ok(())
}
