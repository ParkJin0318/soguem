use futures::FutureExt;
use futures::future::LocalBoxFuture;
use shared_protocol::{GIT_INTENTS, GitCoAuthorsArgs, GitIdentity};
use ui_base::prelude::*;
use ui_kit::ui::{AvatarSize, ControlSize, SearchSource, SearchableItem, Token, TokenSize, Tokenizer, TypeaheadItem};

use crate::parts::PersonAvatar;

const QUERY_DELAY_MS: i64 = 120;

type Person = SearchableItem<GitIdentity>;

fn to_person(identity: GitIdentity) -> Person {
    SearchableItem { id: identity.email.to_lowercase(), label: identity.name.clone(), element: None, auxiliary_data: identity }
}

fn avatar(person: &Person, size: AvatarSize) -> Element {
    rsx! { PersonAvatar { name: person.label.clone(), size, src: person.auxiliary_data.avatar.clone() } }
}

#[component]
pub fn CoAuthorField(
    authors: Vec<GitIdentity>,
    on_change: EventHandler<Vec<GitIdentity>>,
    on_submit: EventHandler<()>,
    #[props(default)] disabled: bool,
    #[props(default)] auto_focus: bool,
) -> Element {
    let intents = use_intent();
    let source = use_hook(|| {
        let ask = move |query: String| -> LocalBoxFuture<'static, Result<Vec<Person>>> {
            let found = intents.call::<Vec<GitIdentity>>(GIT_INTENTS.co_authors, GitCoAuthorsArgs { query: Some(query) });
            async move { Ok(found.await.unwrap_or_default().into_iter().map(to_person).collect()) }.boxed_local()
        };
        SearchSource::new(ask, move || ask(String::new()))
    });
    let value: Vec<Person> = authors.into_iter().map(to_person).collect();
    rsx! {
        Tokenizer {
            label: t!("Co-authors"),
            is_label_hidden: true,
            size: ControlSize::Sm,
            width: "100%",
            placeholder: t!("Co-authors: name or name <email>"),
            search_source: source,
            value,
            on_change: move |people: Vec<Person>| on_change.call(people.into_iter().map(|person| person.auxiliary_data).collect()),
            has_entries_on_focus: true,
            debounce_ms: QUERY_DELAY_MS,
            empty_search_text: t!("No matching people."),
            has_auto_focus: auto_focus,
            is_disabled: disabled,
            render_item: move |person: Person| {
                let email = person.auxiliary_data.email.clone();
                rsx! { TypeaheadItem { icon: avatar(&person, AvatarSize::S20), description: rsx! { "{email}" }, item: person } }
            },
            render_token: move |(person, on_remove): (Person, EventHandler<()>)| {
                let title = format!("{} <{}>", person.label, person.auxiliary_data.email);
                rsx! {
                    Token {
                        size: TokenSize::Sm,
                        label: person.label.clone(),
                        icon: avatar(&person, AvatarSize::S16),
                        on_remove: move |_| on_remove.call(()),
                        is_disabled: disabled,
                        title,
                    }
                }
            },
            on_key_down: move |event: KeyboardEvent| {
                if event.key() != Key::Enter || !event.modifiers().meta() || event.is_composing() {
                    return;
                }
                event.prevent_default();
                on_submit.call(());
            },
        }
    }
}
