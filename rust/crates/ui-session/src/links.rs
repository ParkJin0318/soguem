use ui_base::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InAppLink {
    pub url: String,
    pub beside: bool,
}

pub type InAppLinkOpener = Callback<InAppLink, bool>;

#[derive(Clone, Copy)]
struct InAppLinksContext(Signal<Option<InAppLinkOpener>>);

#[component]
pub fn InAppLinksProvider(open: Option<InAppLinkOpener>, children: Element) -> Element {
    let mut shared = use_context_provider(|| InAppLinksContext(Signal::new(open)));
    if *shared.0.peek() != open {
        shared.0.set(open);
    }
    children
}

#[derive(Clone, Copy, PartialEq)]
pub struct InAppLinks(Option<Signal<Option<InAppLinkOpener>>>);

impl InAppLinks {
    pub fn open(&self, url: &str, beside: bool) -> bool {
        let opener = self.0.and_then(|shared| *shared.peek());
        opener.is_some_and(|open| open.call(InAppLink { url: url.to_owned(), beside }))
    }
}

pub fn use_in_app_links() -> InAppLinks {
    use_hook(|| InAppLinks(try_consume_context::<InAppLinksContext>().map(|shared| shared.0)))
}
