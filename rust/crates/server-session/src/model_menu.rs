use agent_drivers::{AgentKind, Agents, ModelCatalog, SessionConfigChoice, agent_label, config_by_category};
use shared_session::{LiveSessionStatus, ModelRef, SessionExtraChoice, SessionExtraOption, SessionModelGroup, SessionModelItem, SessionModelMenu, model_key};

#[derive(Clone, Copy)]
pub struct ModelMenuInput<'a> {
    pub agents: &'a Agents,
    pub catalog: &'a ModelCatalog,
    pub agent: AgentKind,
    pub status: &'a LiveSessionStatus,
}

fn items(agent: AgentKind, choices: &[SessionConfigChoice], current: Option<&str>) -> Vec<SessionModelItem> {
    choices
        .iter()
        .map(|choice| SessionModelItem {
            key: model_key(&ModelRef { agent, model: choice.value.clone() }),
            label: choice.name.clone(),
            detail: choice.description.clone(),
            current: Some(choice.value.as_str()) == current,
        })
        .collect()
}

pub fn session_model_menu(input: &ModelMenuInput) -> SessionModelMenu {
    let ModelMenuInput { agents, catalog, agent, status } = *input;
    let own = config_by_category(Some(&status.config_options), "model").map(|option| option.options.clone()).unwrap_or_default();
    let own = if own.is_empty() { catalog.models(agent) } else { own };
    let mut groups = Vec::new();
    if !own.is_empty() {
        let label = agents.get(agent).map_or_else(|_| agent_label(agent).to_string(), |definition| definition.label());
        groups.push(SessionModelGroup { agent, label, items: items(agent, &own, status.model.as_deref()) });
    }
    for definition in agents.all() {
        let kind = definition.kind();
        if kind == agent {
            continue;
        }
        let choices = catalog.models(kind);
        if !choices.is_empty() {
            groups.push(SessionModelGroup { agent: kind, label: definition.label(), items: items(kind, &choices, None) });
        }
    }
    SessionModelMenu { groups }
}

const PLACED_CATEGORIES: &[&str] = &["model", "thought_level", "mode"];

pub fn session_extra_options(status: &LiveSessionStatus) -> Vec<SessionExtraOption> {
    let extra = status.config_options.iter().filter(|option| {
        let category = option.category.as_deref();
        category.is_some_and(|category| !PLACED_CATEGORIES.contains(&category)) && option.options.len() >= 2
    });
    extra
        .map(|option| SessionExtraOption {
            id: option.id.clone(),
            label: option.name.clone(),
            current: option.current_value.clone(),
            choices: option
                .options
                .iter()
                .map(|choice| SessionExtraChoice { value: choice.value.clone(), label: choice.name.clone(), detail: choice.description.clone() })
                .collect(),
        })
        .collect()
}
