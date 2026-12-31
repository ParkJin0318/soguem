use std::rc::Rc;

use jskit::{json, text};
use serde_json::Value;
use server_data::sys::{exists, is_directory, join, read_dir, read_text, resolve};
use shared_base::compare_code_units;
use shared_protocol::{SERVER_APP, server_app_executable};

use crate::engine::SessionExtensionHost;
use crate::extensions::{SessionContribution, SessionExtension, SessionExtensionContext};

pub const ENGINE_PACKS: &[&str] = &["soguem", "soguem-design"];

pub const BUNDLED_PACKS: &str = "packs";

const SOURCE_PACKS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../server/packs");

pub fn server_packs_root() -> String {
    let program = std::env::current_exe().ok();
    packs_root_of(program.as_deref().and_then(|program| program.to_str()))
}

pub fn packs_root_of(program: Option<&str>) -> String {
    let installed = format!("/bin/{}", server_app_executable(SERVER_APP.bundle));
    match program.and_then(|program| program.strip_suffix(&installed)) {
        Some(root) => join(&[root, "current", BUNDLED_PACKS]),
        None => resolve(&[SOURCE_PACKS]),
    }
}

pub fn pack_directory(packs_root: &str, pack: &str) -> Option<String> {
    Some(join(&[packs_root, pack])).filter(|path| exists(path))
}

pub fn engine_pack_directories(packs_root: &str) -> Vec<String> {
    ENGINE_PACKS.iter().filter_map(|pack| pack_directory(packs_root, pack)).collect()
}

pub fn is_pack_off(path: &str, packs_root: Option<&str>, off: &[String]) -> bool {
    let target = resolve(&[path]);
    packs_root.is_some_and(|root| off.iter().any(|name| resolve(&[root, name]) == target))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackManifestInfo {
    pub name: String,
    pub title: String,
    pub description: String,
}

pub fn pack_catalog(packs_root: &str) -> Vec<PackManifestInfo> {
    let mut names = read_dir(packs_root).unwrap_or_default();
    names.retain(|name| !name.starts_with('.'));
    names.sort_by(|left, right| compare_code_units(left, right));
    let described = |name: String| {
        let folder = join(&[packs_root, &name]);
        let manifest = join(&[&folder, ".claude-plugin", "plugin.json"]);
        if !is_directory(&folder) || !exists(&manifest) {
            return None;
        }
        let fields = read_text(&manifest).ok().and_then(|text| json::parse(&text)).unwrap_or_default();
        let field = |key: &str| fields.get(key).and_then(Value::as_str).map(text::trim).filter(|value| !value.is_empty()).map(str::to_owned);
        let title = field("displayName").unwrap_or_else(|| name.clone());
        Some(PackManifestInfo { title, description: field("description").unwrap_or_default(), name })
    };
    names.into_iter().filter_map(described).collect()
}

pub struct PackExtension {
    name: String,
    directory: String,
}

impl PackExtension {
    pub fn new(name: &str, directory: &str) -> Self {
        Self { name: name.to_owned(), directory: directory.to_owned() }
    }
}

impl SessionExtension for PackExtension {
    fn name(&self) -> &str {
        &self.name
    }

    fn contribute(&self, _context: &SessionExtensionContext) -> SessionContribution {
        SessionContribution { plugin_dirs: vec![self.directory.clone()], ..Default::default() }
    }
}

pub fn attach_pack<Engine: SessionExtensionHost + ?Sized>(engine: Option<&Engine>, owner: &str, packs_root: Option<&str>, pack: &str) {
    let (Some(engine), Some(packs_root)) = (engine, packs_root) else { return };
    match pack_directory(packs_root, pack) {
        None => engine.unextend(owner),
        Some(directory) => engine.extend(Rc::new(PackExtension::new(owner, &directory))),
    }
}
