use std::sync::LazyLock;

use indexmap::IndexMap;
use zodlite::{Schema, array, boolean, enumeration, object, shape, string};

use super::catalog::{A2UIComponentSpec, action_prop, binding_prop, children_prop, dynamic_string_prop};

pub const A2UI_ICONS: [&str; 20] = [
    "info", "check", "warning", "sparkles", "folder", "user", "key", "link", "code", "review", "ticket", "board", "meeting", "notes", "calendar", "design",
    "crash", "chat", "terminal", "device",
];

fn gap() -> Schema {
    enumeration(["small", "medium", "large"]).optional()
}

fn container(signature: &str, description: &str, props: Schema) -> A2UIComponentSpec {
    A2UIComponentSpec { container: true, ..A2UIComponentSpec::new(signature, description, props) }
}

fn choice_option() -> Schema {
    object(shape! {
        "value": string().min(1),
        "label": string().min(1),
        "description": string().optional(),
        "icon": string().max(40).optional(),
    })
}

pub static BASIC_COMPONENTS: LazyLock<IndexMap<String, A2UIComponentSpec>> = LazyLock::new(|| {
    let icons = A2UI_ICONS.join("|");
    let specs = [
        (
            "Column",
            container(
                "{children:[id], gap?: small|medium|large}",
                "자식을 위에서 아래로 쌓는다. 화면의 뿌리로 흔히 쓴다",
                object(shape! { "children": children_prop(), "gap": gap() }),
            ),
        ),
        (
            "Row",
            container(
                "{children:[id], gap?: small|medium|large}",
                "자식을 옆으로 늘어놓는다. 단추 줄에 쓴다",
                object(shape! { "children": children_prop(), "gap": gap() }),
            ),
        ),
        (
            "Card",
            container(
                "{children:[id], title?}",
                "자식을 테두리 안에 묶는다",
                object(shape! { "children": children_prop(), "title": dynamic_string_prop().optional() }),
            ),
        ),
        ("Divider", A2UIComponentSpec::new("{}", "가는 가로 선", object(shape! {}))),
        (
            "Text",
            A2UIComponentSpec::new(
                "{text, variant?: heading|body|caption}",
                "글. 마크다운의 굵게·목록·링크를 쓸 수 있다",
                object(shape! { "text": dynamic_string_prop(), "variant": enumeration(["heading", "body", "caption"]).optional() }),
            ),
        ),
        ("Icon", A2UIComponentSpec::new(format!("{{name: {icons}}}"), "작은 아이콘", object(shape! { "name": enumeration(A2UI_ICONS) }))),
        (
            "Button",
            A2UIComponentSpec {
                emits_action: true,
                ..A2UIComponentSpec::new(
                    "{label, variant?: primary|secondary, action:{event:{name, context?:{키:{path}}}}}",
                    "누르면 사건을 보낸다. 맥락의 경로는 보낼 때 그 값으로 풀린다. 화면마다 primary 는 하나",
                    object(shape! {
                        "label": dynamic_string_prop(),
                        "variant": enumeration(["primary", "secondary"]).optional(),
                        "action": action_prop(),
                    }),
                )
            },
        ),
        (
            "ChoicePicker",
            A2UIComponentSpec::new(
                format!("{{label?, selection: single|multiple, options:[{{value, label, description?, icon?: {icons}}}], value:{{path}}}}"),
                "선택지 고르기. 값은 single 이면 글자, multiple 이면 글자 배열이다. 선택지에 icon 을 달면 큰 타일로 그린다",
                object(shape! {
                    "label": dynamic_string_prop().optional(),
                    "selection": enumeration(["single", "multiple"]),
                    "options": array(choice_option()).min(1).max(12),
                    "value": binding_prop(),
                }),
            ),
        ),
        (
            "TextField",
            A2UIComponentSpec::new(
                "{label, value:{path}, placeholder?, multiline?: boolean}",
                "글 입력",
                object(shape! {
                    "label": dynamic_string_prop(),
                    "value": binding_prop(),
                    "placeholder": string().optional(),
                    "multiline": boolean().optional(),
                }),
            ),
        ),
        (
            "CheckBox",
            A2UIComponentSpec::new(
                "{label, value:{path}}",
                "켜고 끄기. 값은 true·false",
                object(shape! { "label": dynamic_string_prop(), "value": binding_prop() }),
            ),
        ),
    ];
    specs.into_iter().map(|(name, spec)| (name.to_owned(), spec)).collect()
});
