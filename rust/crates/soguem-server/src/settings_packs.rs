use server_data::APP_ONLY_PACKS;
use server_data::sys::is_directory;
use server_session::packs::{PackManifestInfo, pack_catalog, server_packs_root};
use shared_base::t;
use shared_protocol::{SettingsPackItem, SettingsPacksValue};

fn note() -> String {
    t!(
        "Skill packs loaded into sessions the app starts and into agents in Terminal outside the app (claude links ~/.claude/skills/<pack>, agy uses ~/.gemini/config/plugins/<pack>). A pack you turn off is left out of sessions that start after you save; running sessions keep it. Check Terminal's current state with soguem packs status."
    )
}

fn app_only_note() -> String {
    t!("Loaded only into sessions the app starts, not linked into Terminal. Its tools exist only inside the app process.")
}

fn pack_item(pack: PackManifestInfo) -> SettingsPackItem {
    let PackManifestInfo { name, title, description } = pack;
    let description = match (APP_ONLY_PACKS.contains(&name.as_str()), description.is_empty()) {
        (false, _) => description,
        (true, true) => app_only_note(),
        (true, false) => format!("{description} {}", app_only_note()),
    };
    SettingsPackItem { name, title, description }
}

pub fn settings_packs(root: Option<&str>) -> SettingsPacksValue {
    let root = root.map_or_else(server_packs_root, str::to_owned);
    let without = |problem: String| SettingsPacksValue { root: root.clone(), note: note(), problem: Some(problem), packs: Vec::new() };
    if !is_directory(&root) {
        return without(t!(
            "{root} doesn't exist. If this app was built before packs were bundled, update to a new build. Without it, sessions start without packs.",
            root = root.as_str()
        ));
    }
    let packs: Vec<SettingsPackItem> = pack_catalog(&root).into_iter().map(pack_item).collect();
    if packs.is_empty() {
        return without(t!("{root} has no packs (folders containing .claude-plugin/plugin.json).", root = root.as_str()));
    }
    SettingsPacksValue { root, note: note(), problem: None, packs }
}
