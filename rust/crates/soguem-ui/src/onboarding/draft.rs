use dioxus::prelude::*;
use shared_base::error_message;
use shared_protocol::models::{IntegrationSettings, IntegrationSettingsPatch};
use shared_protocol::protocol::onboarding::{
    ONBOARDING_DRAFT_TOPIC, ONBOARDING_INTENTS, OnboardingChecklistRow, OnboardingDraftPatchArgs, OnboardingDraftValue,
};
use ui_base::{use_core, use_topic};

pub type DraftPatch = IntegrationSettingsPatch;

#[derive(Clone, PartialEq)]
pub struct Draft {
    pub draft: Option<IntegrationSettings>,
    pub checklist: Vec<OnboardingChecklistRow>,
    pub change: Callback<DraftPatch>,
    pub error: Option<String>,
}

#[derive(Clone, PartialEq)]
struct PendingPatch {
    id: u32,
    patch: DraftPatch,
}

fn merged(server: IntegrationSettings, pending: &[PendingPatch]) -> IntegrationSettings {
    pending.iter().fold(server, |settings, entry| settings.patched(entry.patch.clone()))
}

pub fn use_draft() -> Draft {
    let core = use_core();
    let topic = use_topic::<OnboardingDraftValue>(ONBOARDING_DRAFT_TOPIC);
    let mut pending = use_signal(Vec::<PendingPatch>::new);
    let mut error = use_signal(|| None::<String>);
    let mut next = use_hook(|| CopyValue::new(0u32));
    let change = use_callback(move |patch: DraftPatch| {
        let id = *next.peek() + 1;
        next.set(id);
        pending.write().push(PendingPatch { id, patch: patch.clone() });
        error.set(None);
        let reply = core.intent(ONBOARDING_INTENTS.patch, OnboardingDraftPatchArgs { patch }, None);
        spawn(async move {
            let failure = reply.await.err().map(error_message);
            pending.write().retain(|entry| entry.id != id);
            if failure.is_some() {
                error.set(failure);
            }
        });
    });
    let value = topic();
    let draft = value.as_ref().map(|value| merged(value.draft.clone(), &pending.read()));
    Draft { draft, checklist: value.map(|value| value.checklist).unwrap_or_default(), change, error: error() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared_protocol::models::new_integration_settings;

    fn vault(path: &str) -> DraftPatch {
        DraftPatch { vault_path: Some(path.to_owned()), ..DraftPatch::default() }
    }

    #[test]
    fn 보내는_중인_변경은_서버_값_위에_순서대로_얹힌다() {
        let server = new_integration_settings(vault("/server"));
        assert_eq!(merged(server.clone(), &[]), server);
        let modules = DraftPatch { modules: Some(vec!["wiki".into()]), ..DraftPatch::default() };
        let pending = [(1, vault("/first")), (2, modules), (3, vault("/last"))].map(|(id, patch)| PendingPatch { id, patch });
        let draft = merged(server, &pending);
        assert_eq!(draft.vault_path, "/last");
        assert_eq!(draft.modules, ["wiki"]);
    }
}
