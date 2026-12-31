use indexmap::IndexMap;
use shared_base::ModuleID;
use ui_session::SessionPanelSpec;
use view_browser::browser_panels;
use view_desktop::desktop_panels;
use view_devices::device_panels;

use crate::addons::addons;

pub type PanelTable = IndexMap<ModuleID, Vec<SessionPanelSpec>>;

fn module_panels() -> PanelTable {
    let mut table = addons().panels.clone();
    table.insert("devices".to_owned(), device_panels());
    table.insert("desktop".to_owned(), desktop_panels());
    table.insert("browser".to_owned(), browser_panels());
    table
}

pub fn session_panels(modules: &[(ModuleID, bool)]) -> Vec<SessionPanelSpec> {
    session_panels_from(modules, &module_panels())
}

pub fn session_panels_from(modules: &[(ModuleID, bool)], table: &PanelTable) -> Vec<SessionPanelSpec> {
    modules.iter().filter(|(_, enabled)| *enabled).filter_map(|(id, _)| table.get(id)).flatten().cloned().collect()
}
