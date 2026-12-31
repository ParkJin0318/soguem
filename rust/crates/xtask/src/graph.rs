use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use jskit::{Result, Value, bail, err};

use crate::workspace::{cargo, cargo_output};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub license: Option<String>,
    pub license_file: Option<String>,
    pub folder: PathBuf,
    pub local: bool,
}

pub struct Graph {
    packages: HashMap<String, Package>,
    links: HashMap<String, Vec<String>>,
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

impl Graph {
    pub fn parse(metadata: &Value) -> Result<Self> {
        let vendored = Path::new(metadata["workspace_root"].as_str().unwrap_or_default()).join("vendor");
        let mut packages = HashMap::new();
        for package in list(&metadata["packages"]) {
            let (Some(id), Some(name), Some(version), Some(manifest)) =
                (text(&package["id"]), text(&package["name"]), text(&package["version"]), text(&package["manifest_path"]))
            else {
                bail!("cargo metadata 의 답을 읽지 못했습니다");
            };
            let folder = Path::new(&manifest).parent().map(Path::to_path_buf).unwrap_or_default();
            let (license, license_file) = (text(&package["license"]), text(&package["license_file"]));
            let local = package["source"].is_null() && !folder.starts_with(&vendored);
            packages.insert(id, Package { name, version, license, license_file, folder, local });
        }
        let mut links = HashMap::new();
        for node in list(&metadata["resolve"]["nodes"]) {
            let needed = list(&node["deps"]).iter().filter(|link| list(&link["dep_kinds"]).iter().any(|kind| kind["kind"].is_null()));
            links.insert(text(&node["id"]).unwrap_or_default(), needed.filter_map(|link| text(&link["pkg"])).collect());
        }
        Ok(Graph { packages, links })
    }

    pub async fn load(target: &str) -> Result<Self> {
        let mut command = cargo();
        command.args(["metadata", "--quiet", "--format-version", "1", "--filter-platform", target]);
        let output = cargo_output(command).await?;
        if !output.status.success() {
            bail!("cargo metadata 가 실패했습니다");
        }
        Graph::parse(&serde_json::from_slice(&output.stdout)?)
    }

    pub fn behind(&self, roots: &[&str]) -> Result<BTreeSet<Package>> {
        let mut waiting = Vec::new();
        for root in roots {
            let found = self.packages.iter().find(|(_, package)| package.local && package.name == *root);
            waiting.push(found.map(|(id, _)| id.as_str()).ok_or_else(|| err!("워크스페이스에 {root} 이 없습니다"))?);
        }
        let mut seen = BTreeMap::new();
        while let Some(id) = waiting.pop() {
            let Some(package) = self.packages.get(id) else { continue };
            if seen.insert(id, package.clone()).is_none() {
                waiting.extend(self.links.get(id).into_iter().flatten().map(String::as_str));
            }
        }
        Ok(seen.into_values().collect())
    }
}
