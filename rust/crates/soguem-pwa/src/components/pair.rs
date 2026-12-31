use ui_base::prelude::*;

use super::app_mark::AppMark;
use crate::pair::{PairAttempt, pair};

const CODE_LENGTH: usize = 6;

pub fn code_digits(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).take(CODE_LENGTH).collect()
}

pub fn is_whole_code(code: &str) -> bool {
    code.len() == CODE_LENGTH && code.bytes().all(|byte| byte.is_ascii_digit())
}

pub fn failure_text(attempt: PairAttempt) -> Option<String> {
    match attempt {
        PairAttempt::Paired => None,
        PairAttempt::Wrong => Some(t!("The code doesn't match. Check the digits shown on the Mac. After five wrong tries you need to make a new code.")),
        PairAttempt::Expired => Some(t!("No code is available. Make a new pairing code on the Mac.")),
        PairAttempt::Offline => Some(t!("Can't reach the Mac. Make sure the Mac is awake and Tailscale is on.")),
    }
}

#[component]
pub fn Pair(initial_failure: Option<PairAttempt>, on_paired: EventHandler<()>) -> Element {
    let mut code = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut failure = use_signal(|| initial_failure);
    let field = use_element();
    let ready = is_whole_code(&code.read()) && !busy();
    use_mount(move || field.focus());

    let submit = move |event: FormEvent| {
        event.prevent_default();
        if !ready {
            return;
        }
        busy.set(true);
        spawn(async move {
            let entered = code.peek().clone();
            let result = pair(&entered).await;
            busy.set(false);
            if result == PairAttempt::Paired {
                on_paired.call(());
            } else {
                failure.set(Some(result));
            }
        });
    };

    rsx! {
        div { class: "pair-page",
            form { class: "pair-column", onsubmit: submit,
                div { class: "settings-head",
                    AppMark {}
                    h1 { class: "settings-title", {t!("Connect to the Mac")} }
                    p { class: "settings-lead",
                        {t!("Enter the six-digit number from soguem settings → Phone remote → “Create pairing code” on the Mac. Once connected, this device stays connected.")}
                    }
                }
                div {
                    label { class: "field-label", r#for: "pair-code", {t!("Pairing code")} }
                    input {
                        onmounted: field.mount(),
                        id: "pair-code",
                        class: "field-input pair-code",
                        "inputmode": "numeric",
                        "autocomplete": "one-time-code",
                        maxlength: "6",
                        value: "{code}",
                        "aria-invalid": (failure() == Some(PairAttempt::Wrong)).then_some("true"),
                        oninput: move |event| {
                            code.set(code_digits(&event.value()));
                            failure.set(None);
                        },
                    }
                    if let Some(text) = failure().and_then(failure_text) {
                        p { class: "field-error", role: "alert", "{text}" }
                    }
                }
                button { r#type: "submit", class: "btn btn-primary block large", "aria-disabled": (!ready).then_some("true"),
                    if busy() {
                        span { class: "spinner", "aria-hidden": "true" }
                    }
                    if busy() { {t!("Connecting…")} } else { {tc!("pwa", "Connect")} }
                }
            }
        }
    }
}
