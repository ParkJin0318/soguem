use std::rc::Rc;

use ui_base::{ClientAddons, SectionInfo, register_sections};
use ui_session::{InAppLinkOpener, SessionPanelSpec};

pub type Addons = ClientAddons<SessionPanelSpec, InAppLinkOpener>;

fn client_addons() -> Addons {
    Addons::default()
}

fn load() -> Rc<Addons> {
    let addons = client_addons();
    let sections: Vec<SectionInfo> =
        addons.sections.iter().map(|(id, section)| SectionInfo { id: id.clone(), title: section.title.clone(), icon: section.icon }).collect();
    register_sections(&sections);
    Rc::new(addons)
}

thread_local! {
    static ADDONS: Rc<Addons> = load();
}

pub fn addons() -> Rc<Addons> {
    ADDONS.with(Rc::clone)
}
