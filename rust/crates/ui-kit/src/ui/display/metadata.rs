use ui_base::prelude::*;

use crate::ui::hooks::merged;
use crate::ui::layout::{Length, attribute, joined, styled, taken, use_provided};

jskit::string_enum! {
    pub enum MetadataOrientation { Vertical = "vertical", Horizontal = "horizontal" }
    pub enum MetadataLabelPosition { Start = "start", Top = "top" }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetadataColumns {
    Single,
    Multi,
    Count(i64),
}

impl From<i32> for MetadataColumns {
    fn from(count: i32) -> Self {
        MetadataColumns::Count(i64::from(count))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MetadataLabel {
    pub position: Option<MetadataLabelPosition>,
    pub width: Option<Length>,
}

#[derive(Clone, Copy)]
struct MetadataScope(Signal<MetadataLabelPosition>);

fn label_position(orientation: MetadataOrientation, own: Option<MetadataLabelPosition>, is_multi: bool) -> MetadataLabelPosition {
    if orientation == MetadataOrientation::Horizontal {
        return MetadataLabelPosition::Top;
    }
    own.unwrap_or(if is_multi { MetadataLabelPosition::Top } else { MetadataLabelPosition::Start })
}

#[component]
pub fn MetadataList(
    #[props(default = MetadataOrientation::Vertical)] orientation: MetadataOrientation,
    #[props(default = MetadataColumns::Single, into)] columns: MetadataColumns,
    label: Option<MetadataLabel>,
    title: Option<Element>,
    class: Option<String>,
    style: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let title_id = use_id();
    let label = label.unwrap_or_default();
    let is_multi = columns != MetadataColumns::Single;
    let mode = label_position(orientation, label.position, is_multi);
    use_provided(mode, MetadataScope);

    let mut own_style = label.width.map(|width| format!("--meta-label-width: {}", width.css()));
    if let MetadataColumns::Count(count) = columns {
        own_style = joined(own_style.as_deref(), Some(&format!("grid-template-columns: repeat({}, minmax(0, 1fr))", count.max(1))));
    }
    let mut attributes = attributes;
    let named_by = taken(&mut attributes, "aria-labelledby");
    let mut own = styled([], joined(style.as_deref(), own_style.as_deref()).as_deref());
    own.push(attribute("aria-labelledby", if title.is_some() { Some(title_id.clone()) } else { named_by }));
    let all = merged(attributes, own);
    let layout = match (orientation, columns, mode) {
        (MetadataOrientation::Horizontal, ..) => "flex flex-wrap gap-x-6 gap-y-2",
        (_, MetadataColumns::Multi, _) => "grid gap-x-6 gap-y-3 grid-cols-[repeat(auto-fill,minmax(160px,1fr))]",
        (_, MetadataColumns::Count(_), _) => "grid gap-x-6 gap-y-3",
        (_, MetadataColumns::Single, MetadataLabelPosition::Start) => {
            "grid grid-cols-[var(--meta-label-width,fit-content(40%))_minmax(0,1fr)] items-baseline gap-x-3 gap-y-2"
        }
        (_, MetadataColumns::Single, MetadataLabelPosition::Top) => "flex flex-col gap-3",
    };
    let list = rsx! {
        dl { class: classes!("m-0 min-w-0", layout, class), ..all, {children} }
    };
    let Some(title) = title else { return list };
    rsx! {
        div { class: "flex min-w-0 flex-col gap-2",
            div { id: "{title_id}", class: "text-body font-semibold text-ink", {title} }
            {list}
        }
    }
}

#[component]
pub fn MetadataListItem(#[props(into)] label: Element, class: Option<String>, children: Element) -> Element {
    let mode = use_hook(try_consume_context::<MetadataScope>).map_or(MetadataLabelPosition::Start, |scope| scope.0.cloned());
    let class = if mode == MetadataLabelPosition::Start { classes!("contents", class) } else { classes!("flex min-w-0 flex-col gap-0.5", class) };
    rsx! {
        div { class,
            dt { class: "min-w-0 text-meta text-ink-secondary wrap-break-word", {label} }
            dd { class: "m-0 min-w-0 text-body text-ink wrap-break-word", {children} }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 이름표_자리는_방향과_칸_수를_따른다() {
        use MetadataLabelPosition::{Start, Top};
        use MetadataOrientation::{Horizontal, Vertical};
        assert_eq!(label_position(Horizontal, Some(Start), false), Top);
        assert_eq!(label_position(Vertical, None, false), Start);
        assert_eq!(label_position(Vertical, None, true), Top);
        assert_eq!(label_position(Vertical, Some(Start), true), Start);
    }
}
