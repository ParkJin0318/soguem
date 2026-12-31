use serde::Serialize;
use serde::de::DeserializeOwned;
use shared_protocol::{GitActionReply, NoArgs};
use ui_base::prelude::*;

#[derive(Clone, Copy, PartialEq)]
pub struct Report {
    error: Signal<Option<String>>,
    message: Signal<Option<String>>,
}

pub(crate) fn put<T: 'static>(mut signal: Signal<T>, value: T) {
    if let Ok(mut slot) = signal.try_write() {
        *slot = value;
    }
}

impl Report {
    pub fn new(error: Signal<Option<String>>, message: Signal<Option<String>>) -> Self {
        Report { error, message }
    }

    pub fn error(&self, text: impl Into<String>) {
        put(self.message, None);
        put(self.error, Some(text.into()));
    }

    pub fn message(&self, text: impl Into<String>) {
        put(self.error, None);
        put(self.message, Some(text.into()));
    }

    fn is_shown(&self) -> bool {
        self.error.try_peek().is_ok()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Desk {
    core: Core,
    report: Report,
}

pub(crate) fn use_desk(report: Report) -> Desk {
    Desk { core: use_core(), report }
}

impl Desk {
    pub fn ask<R: DeserializeOwned + 'static>(&self, name: &str, args: impl Serialize, key: Option<&str>, done: impl FnOnce(Result<R>) + 'static) {
        let (root, report) = (ScopeHandle::root(), self.report);
        self.core.intent(name, args, key).on_settle(move |result| {
            let answer = result.clone().and_then(|payload| payload.parse::<R>());
            root.run(|| {
                if report.is_shown() {
                    done(answer);
                }
            });
        });
    }

    pub fn then<R: DeserializeOwned + 'static>(&self, name: &str, args: impl Serialize, done: impl FnOnce(R) + 'static) {
        let report = self.report;
        self.ask(name, args, Some(name), move |answer: Result<R>| match answer {
            Ok(answer) => done(answer),
            Err(failure) => report.error(failure.message()),
        });
    }

    pub fn run(&self, name: &str, args: impl Serialize) {
        self.run_keyed(name, args, name);
    }

    pub fn run_keyed(&self, name: &str, args: impl Serialize, key: &str) {
        let report = self.report;
        self.ask(name, args, Some(key), move |answer: Result<Value>| {
            if let Err(failure) = answer {
                report.error(failure.message());
            }
        });
    }

    pub fn act(&self, name: &str, args: impl Serialize, done: impl FnOnce() + 'static) {
        let report = self.report;
        self.ask(name, args, Some(name), move |answer: Result<Option<GitActionReply>>| {
            match answer {
                Ok(reply) => {
                    if let Some(message) = reply.and_then(|reply| reply.message) {
                        report.message(message);
                    }
                }
                Err(failure) => report.error(failure.message()),
            }
            done();
        });
    }

    pub fn act_plain(&self, name: &str) {
        self.act(name, NoArgs, || {});
    }

    pub fn report(&self) -> Report {
        self.report
    }
}

pub(crate) fn open_in_app(shell: &shell::ShellBridge, path: String) {
    let shell = shell.clone();
    ScopeHandle::root().run(|| {
        spawn(async move {
            let _ = shell.open_path(&path).await;
        });
    });
}

pub(crate) fn reveal(shell: &shell::ShellBridge, path: &str) {
    let _ = shell.reveal_path(path);
}

pub(crate) fn choose_into(shell: &shell::ShellBridge, from: Option<String>, target: Signal<Option<String>>) {
    let shell = shell.clone();
    ScopeHandle::root().run(|| {
        spawn(async move {
            if let Some(path) = shell.choose_directory(from.as_deref()).await.ok().flatten().filter(|path| !path.is_empty()) {
                put(target, Some(path));
            }
        });
    });
}

pub(crate) fn open_page(url: &str) {
    if let Some(window) = web_sys::window() {
        let _ = window.open_with_url_and_target_and_features(url, "_blank", "noopener,noreferrer");
    }
}

pub(crate) fn use_seed<T: PartialEq + 'static>(next: T, seed: impl FnOnce(&T)) {
    let mut seen = use_hook(|| CopyValue::new(None::<T>));
    if seen.peek().as_ref() != Some(&next) {
        seed(&next);
        seen.set(Some(next));
    }
}

pub(crate) fn is_submit(event: &KeyboardEvent) -> bool {
    event.key() == Key::Enter && !event.is_composing()
}

pub(crate) fn matches_filter(text: &str, filter: &str) -> bool {
    text.to_lowercase().contains(&jskit::text::trim(filter).to_lowercase())
}

pub(crate) fn joined(parts: impl IntoIterator<Item = Option<String>>) -> String {
    parts.into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 거르는_말은_앞뒤_빈칸과_대소문자를_보지_않는다() {
        assert!(matches_filter("Soguem ~/code", " SOG "));
        assert!(matches_filter("아무거나", "  "));
        assert!(!matches_filter("Soguem", "wiki"));
    }

    #[test]
    fn 빈_조각은_잇지_않는다() {
        assert_eq!(joined([Some("a".to_owned()), None, Some(String::new()), Some("b".to_owned())]), "a · b");
    }
}
