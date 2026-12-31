use shared_protocol::intents::SettingsPacks;
use shared_protocol::{Intent, SettingsPacksValue};
use ui_base::prelude::*;
use ui_kit::{ProblemRow, Spinner, ToggleRow};

use super::group::SettingsGroup;
use super::page::Settings;

#[component]
pub fn PackList(settings: Settings, on_change: EventHandler<Vec<String>>) -> Element {
    let query = use_query::<SettingsPacksValue>(SettingsPacks::NAME, Some(json!({})));
    let Some(value) = query.data() else {
        return rsx! {
            SettingsGroup { title: t!("Skill packs"),
                if let Some(error) = query.error() {
                    ProblemRow { "{error}" }
                } else {
                    Spinner {}
                }
            }
        };
    };
    let off = settings.packs_off;
    let on = value.packs.iter().filter(|pack| !off.contains(&pack.name)).count();
    let summary = (!value.packs.is_empty()).then(|| t!("{on}/{total} on", on = on, total = value.packs.len()));
    rsx! {
        SettingsGroup { title: t!("Skill packs"), description: value.note, summary,
            if let Some(problem) = value.problem {
                ProblemRow { label: "packs", "{problem}" }
            }
            for pack in value.packs {
                ToggleRow {
                    key: "{pack.name}",
                    label: pack.title,
                    hint: pack.description,
                    checked: !off.contains(&pack.name),
                    on_change: {
                        let off = off.clone();
                        move |on: bool| {
                            let mut next: Vec<String> = off.iter().filter(|name| **name != pack.name).cloned().collect();
                            if !on {
                                next.push(pack.name.clone());
                            }
                            on_change.call(next);
                        }
                    },
                }
            }
        }
    }
}
