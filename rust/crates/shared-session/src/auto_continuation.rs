use shared_base::t;

pub struct Continuation {
    pub prompt: &'static str,
    display: fn() -> String,
}

impl Continuation {
    pub fn display(&self) -> String {
        (self.display)()
    }
}

pub const QUIT_CONTINUATION: Continuation = Continuation {
    prompt: "The app was quit while you were working. Please continue from where you left off.",
    display: || t!("Continuing the work that stopped while the app was closed."),
};

pub const SLEEP_CONTINUATION: Continuation = Continuation {
    prompt: "My computer went to sleep while you were working. Please continue from where you left off.",
    display: || t!("Continuing the work that was cut off while the Mac was asleep."),
};

pub fn auto_continuation_display(text: &str) -> Option<String> {
    [QUIT_CONTINUATION, SLEEP_CONTINUATION].iter().find(|entry| entry.prompt == text).map(Continuation::display)
}
