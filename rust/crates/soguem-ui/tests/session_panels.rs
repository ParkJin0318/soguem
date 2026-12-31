use indexmap::IndexMap;
use shared_base::ModuleID;
use soguem_ui::session_panels::{session_panels, session_panels_from};
use ui_base::icons::Layers;
use ui_base::prelude::*;
use ui_session::{SessionPanelProps, SessionPanelSpec};
use view_devices::device_panels;

fn empty(_: SessionPanelProps) -> Element {
    VNode::empty()
}

fn panel(id: &str) -> SessionPanelSpec {
    SessionPanelSpec::new(id, id, Layers, empty)
}

fn ids(panels: Vec<SessionPanelSpec>) -> Vec<String> {
    panels.into_iter().map(|spec| spec.id).collect()
}

#[test]
fn 켠_모듈의_패널만_명세_순서로_내린다() {
    let table = IndexMap::from([("wiki".to_owned(), vec![panel("wiki.related")]), ("devices".to_owned(), vec![panel("devices.screen"), panel("devices.log")])]);
    let modules: Vec<(ModuleID, bool)> = [("devices", true), ("wiki", false), ("sessions", true)].map(|(id, enabled)| (id.to_owned(), enabled)).into();
    assert_eq!(ids(session_panels_from(&modules, &table)), ["devices.screen", "devices.log"]);
    assert_eq!(ids(session_panels(&modules)), ids(device_panels()));
    let only_sessions: Vec<_> = modules.iter().map(|(id, _)| (id.clone(), id == "sessions")).collect();
    assert_eq!(ids(session_panels(&only_sessions)), Vec::<String>::new());
}
