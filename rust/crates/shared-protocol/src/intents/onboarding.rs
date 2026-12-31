use zodlite::{Schema, object, record, shape, string, unknown};

use super::no_args;
use crate::protocol::*;
use crate::wire::NoArgs;

fn anything() -> Schema {
    no_args().passthrough()
}

intents! {
    "onboarding.open" => OnboardingOpen(NoArgs) -> () = anything();
    "onboarding.draft.patch" => OnboardingDraftPatch(OnboardingDraftFields) -> () = object(shape! { "patch": record(unknown()) });
    "onboarding.chat.start" => OnboardingChatStart(NoArgs) -> () = anything();
    "onboarding.chat.send" => OnboardingChatSend(OnboardingChatSendArgs) -> () = object(shape! { "text": string().max(4000) });
    "onboarding.chat.action" => OnboardingChatAction(OnboardingChatActionArgs) -> () = object(shape! {
        "surfaceId": string(), "componentId": string(), "dataModel": record(unknown()),
    });
    "onboarding.chat.stop" => OnboardingChatStop(NoArgs) -> () = anything();
    "onboarding.start" => OnboardingStart(NoArgs) -> () = anything();
}
