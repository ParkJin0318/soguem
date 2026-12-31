use dioxus::prelude::*;

macro_rules! icon {
    ($name:ident $classes:literal $($shapes:tt)*) => {
        #[allow(non_snake_case)]
        pub fn $name(props: IconProps) -> Element {
            draw($classes, rsx! { $($shapes)* }, props)
        }
    };
}

#[rustfmt::skip]
mod set;

pub use set::*;

pub type LucideIcon = fn(IconProps) -> Element;

#[derive(Props, Clone, PartialEq)]
pub struct IconProps {
    #[props(default = 24.0, into)]
    pub size: f64,
    #[props(default, into)]
    pub class: String,
    #[props(default = 2.0, into)]
    pub stroke_width: f64,
    #[props(default = "currentColor".to_owned(), into)]
    pub color: String,
    #[props(default = "none".to_owned(), into)]
    pub fill: String,
    #[props(extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
}

fn with_class(classes: &str, extra: &str) -> String {
    let mut out = classes.to_owned();
    for class in extra.split_whitespace() {
        if !out.split(' ').any(|known| known == class) {
            out.push(' ');
            out.push_str(class);
        }
    }
    out
}

fn is_labelled(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        (attribute.name.starts_with("aria-") || matches!(attribute.name, "role" | "title")) && attribute.value != dioxus::core::AttributeValue::None
    })
}

fn draw(classes: &str, shapes: Element, props: IconProps) -> Element {
    let hidden = (!is_labelled(&props.attributes)).then_some("true");
    rsx! {
        svg {
            xmlns: "http://www.w3.org/2000/svg",
            width: "{props.size}",
            height: "{props.size}",
            view_box: "0 0 24 24",
            fill: props.fill,
            stroke: props.color,
            stroke_width: "{props.stroke_width}",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            class: with_class(classes, &props.class),
            "aria-hidden": hidden,
            ..props.attributes,
            {shapes}
        }
    }
}
