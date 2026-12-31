use dioxus::prelude::*;
use serde_json::json;
use shared_protocol::protocol::onboarding::ONBOARDING_INTENTS;
use ui_base::{Reply, use_core, use_pending};

#[derive(Clone, PartialEq)]
pub struct OnboardingStarter {
    launch: Callback<(), Reply>,
    pub pending: bool,
    pub starting: bool,
}

impl OnboardingStarter {
    pub fn start(&self) -> Reply {
        self.launch.call(())
    }
}

#[derive(Clone, Copy)]
struct StartContext(Signal<OnboardingStarter>);

pub fn use_starter_value() -> OnboardingStarter {
    let core = use_core();
    let pending = use_pending(ONBOARDING_INTENTS.start);
    let mut started = use_signal(|| false);
    let launch = use_callback(move |()| {
        let reply = core.intent(ONBOARDING_INTENTS.start, json!({}), Some(ONBOARDING_INTENTS.start));
        let answer = reply.clone();
        spawn(async move {
            if answer.await.is_ok() {
                started.set(true);
            }
        });
        reply
    });
    OnboardingStarter { launch, pending, starting: started() }
}

pub(super) fn use_shared<T: Clone + PartialEq + 'static>(value: T) -> Signal<T> {
    let initial = value.clone();
    let mut held = use_hook(|| Signal::new(initial));
    if *held.peek() != value {
        held.set(value);
    }
    held
}

#[component]
pub fn StarterProvider(value: OnboardingStarter, children: Element) -> Element {
    let held = use_shared(value);
    use_context_provider(|| StartContext(held));
    children
}

pub fn use_starter() -> OnboardingStarter {
    let context = try_use_context::<StartContext>().expect("온보딩의 [시작]은 StarterProvider 안에서 쓴다");
    (context.0)()
}
