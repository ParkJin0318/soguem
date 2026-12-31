use ui_base::storage;

const LEGACY_PREFIX: &str = "soguem-app.";
const LEGACY_KEYS: [&str; 4] = ["deviceId", "sidebarHidden", "collapsedGroups", "pushPrompted"];

pub fn storage_key(name: &str) -> String {
    format!("soguem.{name}")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LegacyMove {
    pub from: String,
    pub to: String,
    pub value: Option<String>,
}

pub fn legacy_moves(read: impl Fn(&str) -> Option<String>) -> Vec<LegacyMove> {
    let moved = |name: &&str| {
        let from = format!("{LEGACY_PREFIX}{name}");
        let value = read(&from)?;
        let to = storage_key(name);
        let value = read(&to).is_none().then_some(value);
        Some(LegacyMove { from, to, value })
    };
    LEGACY_KEYS.iter().filter_map(moved).collect()
}

pub fn migrate_legacy_storage() {
    for LegacyMove { from, to, value } in legacy_moves(storage::get) {
        if value.is_some_and(|value| !storage::set(&to, &value)) {
            return;
        }
        storage::remove(&from);
    }
}
