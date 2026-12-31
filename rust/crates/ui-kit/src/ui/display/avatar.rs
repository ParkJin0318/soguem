use dioxus::core::SuperFrom;
use jskit::text;
use ui_base::prelude::*;

use crate::ui::hooks::{emit, merged};
use crate::ui::layout::{attribute, styled, taken, use_provided};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AvatarSize {
    S16,
    S20,
    S24,
    S32,
    S36,
    S40,
    S48,
}

impl AvatarSize {
    pub fn px(self) -> i32 {
        match self {
            AvatarSize::S16 => 16,
            AvatarSize::S20 => 20,
            AvatarSize::S24 => 24,
            AvatarSize::S32 => 32,
            AvatarSize::S36 => 36,
            AvatarSize::S40 => 40,
            AvatarSize::S48 => 48,
        }
    }
}

impl From<i32> for AvatarSize {
    fn from(px: i32) -> Self {
        match px {
            16 => AvatarSize::S16,
            20 => AvatarSize::S20,
            24 => AvatarSize::S24,
            32 => AvatarSize::S32,
            36 => AvatarSize::S36,
            40 => AvatarSize::S40,
            48 => AvatarSize::S48,
            _ => panic!("{px} is not an avatar size"),
        }
    }
}

pub struct AvatarSizeMarker;

impl SuperFrom<i32, AvatarSizeMarker> for Option<AvatarSize> {
    fn super_from(px: i32) -> Self {
        Some(AvatarSize::from(px))
    }
}

fn initial_class(size: AvatarSize) -> &'static str {
    match size {
        AvatarSize::S16 | AvatarSize::S20 | AvatarSize::S24 => "text-key",
        AvatarSize::S32 => "text-meta",
        AvatarSize::S36 | AvatarSize::S40 => "text-body",
        AvatarSize::S48 => "text-item",
    }
}

const IDENTITIES: [&str; 10] = ["blue", "cyan", "green", "orange", "pink", "purple", "red", "teal", "yellow", "silver"];

pub fn identity_of(name: &str) -> &'static str {
    let hash = name.chars().fold(0u32, |hash, character| hash.wrapping_mul(31).wrapping_add(u32::from(character)));
    IDENTITIES[hash as usize % IDENTITIES.len()]
}

pub fn avatar_initial(name: &str) -> String {
    text::trim(name).chars().next().map(|first| first.to_uppercase().collect()).unwrap_or_default()
}

#[derive(Clone, Copy)]
struct AvatarGroupScope(Signal<AvatarSize>);

fn use_group_size() -> Option<AvatarSize> {
    use_hook(try_consume_context::<AvatarGroupScope>).map(|scope| scope.0.cloned())
}

#[derive(Clone, Debug, PartialEq)]
pub enum AvatarTooltip {
    Name,
    Off,
    Text(String),
}

impl From<bool> for AvatarTooltip {
    fn from(on: bool) -> Self {
        if on { AvatarTooltip::Name } else { AvatarTooltip::Off }
    }
}

impl From<&str> for AvatarTooltip {
    fn from(text: &str) -> Self {
        AvatarTooltip::Text(text.to_owned())
    }
}

impl From<String> for AvatarTooltip {
    fn from(text: String) -> Self {
        AvatarTooltip::Text(text)
    }
}

#[component]
pub fn Avatar(
    name: String,
    size: Option<AvatarSize>,
    src: Option<String>,
    on_error: Option<EventHandler<()>>,
    #[props(default = AvatarTooltip::Name, into)] tooltip: AvatarTooltip,
    class: Option<String>,
    style: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let group = use_group_size();
    let size = group.or(size).unwrap_or(AvatarSize::S36);
    let mut failed = use_signal(|| None::<String>);
    let image = src.filter(|src| failed.read().as_ref() != Some(src));
    let mut attributes = attributes;
    let hidden = taken(&mut attributes, "aria-hidden");
    let is_hidden = hidden.as_deref() == Some("true");
    let identity = identity_of(&name);
    let px = size.px();
    let title = match tooltip {
        AvatarTooltip::Off => None,
        AvatarTooltip::Name => Some(name.clone()).filter(|name| !name.is_empty()),
        AvatarTooltip::Text(text) => Some(text),
    };
    let mut own = styled(
        [
            ("--_avatar-tint", Some(format!("var(--tint-{identity})"))),
            ("--_avatar-ink", Some(format!("var(--identity-{identity})"))),
            ("width", Some(format!("{px}px"))),
            ("height", Some(format!("{px}px"))),
        ],
        style.as_deref(),
    );
    own.push(attribute("aria-hidden", hidden));
    own.push(attribute("role", (!is_hidden).then(|| "img".to_owned())));
    own.push(attribute("aria-label", (!is_hidden).then(|| name.clone())));
    own.push(attribute("title", title));
    let all = merged(attributes, own);
    let initial = avatar_initial(&name);
    rsx! {
        span {
            class: classes!(
                "relative inline-flex flex-none select-none items-center justify-center overflow-hidden rounded-full font-medium leading-none",
                "bg-[var(--avatar-tint,var(--_avatar-tint))] text-[color:var(--avatar-ink,var(--_avatar-ink))]",
                initial_class(size),
                group.is_some().then_some("ring-[1.5px] ring-[color:var(--avatar-ring,var(--color-app))]"),
                class,
            ),
            ..all,
            if let Some(src) = image {
                img {
                    src: "{src}",
                    alt: "",
                    draggable: "false",
                    class: "size-full object-cover",
                    onerror: move |_| {
                        failed.set(Some(src.clone()));
                        emit(on_error, ());
                    },
                }
            } else {
                span { "aria-hidden": "true", "{initial}" }
            }
        }
    }
}

#[component]
pub fn AvatarGroup(
    #[props(default = AvatarSize::S36, into)] size: AvatarSize,
    class: Option<String>,
    style: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    use_provided(size, AvatarGroupScope);
    let all = merged(attributes, styled([("--_avatar-size", Some(format!("{}px", size.px())))], style.as_deref()));
    rsx! {
        span { class: classes!("inline-flex flex-none items-center [&>*+*]:-ms-[calc(var(--_avatar-size)/4)]", class), ..all, {children} }
    }
}

#[component]
pub fn AvatarGroupOverflow(
    count: i64,
    class: Option<String>,
    style: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let size = use_group_size().unwrap_or(AvatarSize::S36);
    let px = Some(format!("{}px", size.px()));
    let all = merged(attributes, styled([("width", px.clone()), ("height", px)], style.as_deref()));
    rsx! {
        span {
            role: "img",
            "aria-label": t!("{count} more", count = count),
            class: classes!(
                "inline-flex flex-none select-none items-center justify-center rounded-full bg-control font-medium leading-none tabular-nums text-ink-secondary",
                "ring-[1.5px] ring-[color:var(--avatar-ring,var(--color-app))]",
                initial_class(size),
                class,
            ),
            ..all,
            "+" "{count}"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn golden(name: &str) -> Vec<serde_json::Value> {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/logic.json");
        let golden: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        golden[name].as_array().filter(|list| !list.is_empty()).unwrap().clone()
    }

    #[test]
    fn 이름의_색이_골든과_같다() {
        for case in golden("identities") {
            assert_eq!(Some(identity_of(case["name"].as_str().unwrap())), case["color"].as_str(), "{}", case["name"]);
        }
    }

    #[test]
    fn 머리글자는_첫_글자를_키워_쓴다() {
        assert_eq!(["ann", "  김하나", "élan", "👍 ok", "", "ßa"].map(avatar_initial), ["A", "김", "É", "👍", "", "SS"]);
    }
}
