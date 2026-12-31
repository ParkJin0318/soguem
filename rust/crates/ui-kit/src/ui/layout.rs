mod node;
mod resize;
mod style;
mod toolbar;

use jskit::num;
use ui_base::prelude::*;

pub(crate) use node::{attribute, is_renderable, is_text, rendered, tagged, taken, text_of, use_provided};
pub(crate) use style::{joined, px, styled};

pub use resize::{
    ResizableDirection, ResizableLink, ResizableOptions, ResizableProps, ResizableRegion, ResizeBounds, ResizeHandle, ResizeKey, SavedSize, parse_saved_size,
    resize_key, use_resizable,
};
pub use style::Length;
pub use toolbar::{Toolbar, ToolbarSide, ToolbarSize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SpacingStep {
    S0,
    S05,
    S1,
    S15,
    S2,
    S3,
    S4,
    S5,
    S6,
    S8,
    S10,
}

impl SpacingStep {
    pub const ALL: [SpacingStep; 11] = [
        SpacingStep::S0,
        SpacingStep::S05,
        SpacingStep::S1,
        SpacingStep::S15,
        SpacingStep::S2,
        SpacingStep::S3,
        SpacingStep::S4,
        SpacingStep::S5,
        SpacingStep::S6,
        SpacingStep::S8,
        SpacingStep::S10,
    ];

    pub fn value(self) -> f64 {
        match self {
            SpacingStep::S0 => 0.0,
            SpacingStep::S05 => 0.5,
            SpacingStep::S1 => 1.0,
            SpacingStep::S15 => 1.5,
            SpacingStep::S2 => 2.0,
            SpacingStep::S3 => 3.0,
            SpacingStep::S4 => 4.0,
            SpacingStep::S5 => 5.0,
            SpacingStep::S6 => 6.0,
            SpacingStep::S8 => 8.0,
            SpacingStep::S10 => 10.0,
        }
    }
}

impl From<f64> for SpacingStep {
    fn from(value: f64) -> Self {
        Self::ALL.into_iter().find(|step| step.value() == value).unwrap_or_else(|| panic!("{value} is not a spacing step"))
    }
}

impl From<i32> for SpacingStep {
    fn from(value: i32) -> Self {
        Self::from(f64::from(value))
    }
}

pub struct SpacingMarker;

impl dioxus::core::SuperFrom<i32, SpacingMarker> for Option<SpacingStep> {
    fn super_from(value: i32) -> Self {
        Some(SpacingStep::from(value))
    }
}

impl dioxus::core::SuperFrom<f64, SpacingMarker> for Option<SpacingStep> {
    fn super_from(value: f64) -> Self {
        Some(SpacingStep::from(value))
    }
}

pub mod space {
    use super::SpacingStep;

    pub fn gap(step: SpacingStep) -> &'static str {
        match step {
            SpacingStep::S0 => "gap-0",
            SpacingStep::S05 => "gap-0.5",
            SpacingStep::S1 => "gap-1",
            SpacingStep::S15 => "gap-1.5",
            SpacingStep::S2 => "gap-2",
            SpacingStep::S3 => "gap-3",
            SpacingStep::S4 => "gap-4",
            SpacingStep::S5 => "gap-5",
            SpacingStep::S6 => "gap-6",
            SpacingStep::S8 => "gap-8",
            SpacingStep::S10 => "gap-10",
        }
    }

    pub fn gap_x(step: SpacingStep) -> &'static str {
        match step {
            SpacingStep::S0 => "gap-x-0",
            SpacingStep::S05 => "gap-x-0.5",
            SpacingStep::S1 => "gap-x-1",
            SpacingStep::S15 => "gap-x-1.5",
            SpacingStep::S2 => "gap-x-2",
            SpacingStep::S3 => "gap-x-3",
            SpacingStep::S4 => "gap-x-4",
            SpacingStep::S5 => "gap-x-5",
            SpacingStep::S6 => "gap-x-6",
            SpacingStep::S8 => "gap-x-8",
            SpacingStep::S10 => "gap-x-10",
        }
    }

    pub fn gap_y(step: SpacingStep) -> &'static str {
        match step {
            SpacingStep::S0 => "gap-y-0",
            SpacingStep::S05 => "gap-y-0.5",
            SpacingStep::S1 => "gap-y-1",
            SpacingStep::S15 => "gap-y-1.5",
            SpacingStep::S2 => "gap-y-2",
            SpacingStep::S3 => "gap-y-3",
            SpacingStep::S4 => "gap-y-4",
            SpacingStep::S5 => "gap-y-5",
            SpacingStep::S6 => "gap-y-6",
            SpacingStep::S8 => "gap-y-8",
            SpacingStep::S10 => "gap-y-10",
        }
    }

    pub fn p(step: SpacingStep) -> &'static str {
        match step {
            SpacingStep::S0 => "p-0",
            SpacingStep::S05 => "p-0.5",
            SpacingStep::S1 => "p-1",
            SpacingStep::S15 => "p-1.5",
            SpacingStep::S2 => "p-2",
            SpacingStep::S3 => "p-3",
            SpacingStep::S4 => "p-4",
            SpacingStep::S5 => "p-5",
            SpacingStep::S6 => "p-6",
            SpacingStep::S8 => "p-8",
            SpacingStep::S10 => "p-10",
        }
    }

    pub fn px(step: SpacingStep) -> &'static str {
        match step {
            SpacingStep::S0 => "px-0",
            SpacingStep::S05 => "px-0.5",
            SpacingStep::S1 => "px-1",
            SpacingStep::S15 => "px-1.5",
            SpacingStep::S2 => "px-2",
            SpacingStep::S3 => "px-3",
            SpacingStep::S4 => "px-4",
            SpacingStep::S5 => "px-5",
            SpacingStep::S6 => "px-6",
            SpacingStep::S8 => "px-8",
            SpacingStep::S10 => "px-10",
        }
    }

    pub fn pt(step: SpacingStep) -> &'static str {
        match step {
            SpacingStep::S0 => "pt-0",
            SpacingStep::S05 => "pt-0.5",
            SpacingStep::S1 => "pt-1",
            SpacingStep::S15 => "pt-1.5",
            SpacingStep::S2 => "pt-2",
            SpacingStep::S3 => "pt-3",
            SpacingStep::S4 => "pt-4",
            SpacingStep::S5 => "pt-5",
            SpacingStep::S6 => "pt-6",
            SpacingStep::S8 => "pt-8",
            SpacingStep::S10 => "pt-10",
        }
    }

    pub fn pb(step: SpacingStep) -> &'static str {
        match step {
            SpacingStep::S0 => "pb-0",
            SpacingStep::S05 => "pb-0.5",
            SpacingStep::S1 => "pb-1",
            SpacingStep::S15 => "pb-1.5",
            SpacingStep::S2 => "pb-2",
            SpacingStep::S3 => "pb-3",
            SpacingStep::S4 => "pb-4",
            SpacingStep::S5 => "pb-5",
            SpacingStep::S6 => "pb-6",
            SpacingStep::S8 => "pb-8",
            SpacingStep::S10 => "pb-10",
        }
    }
}

jskit::string_enum! {
    pub enum MainAlign { Start = "start", Center = "center", End = "end", Between = "between", Around = "around", Evenly = "evenly" }
    pub enum CrossAlign { Start = "start", Center = "center", End = "end", Stretch = "stretch" }
    pub enum StackWrap { Nowrap = "nowrap", Wrap = "wrap", WrapReverse = "wrap-reverse" }
    pub enum StackItemSize { Static = "static", Fill = "fill" }
    pub enum GridRepeat { Fill = "fill", Fit = "fit" }
    pub enum LayoutHeight { Fill = "fill", Auto = "auto" }
}

fn justify(align: MainAlign) -> &'static str {
    match align {
        MainAlign::Start => "justify-start",
        MainAlign::Center => "justify-center",
        MainAlign::End => "justify-end",
        MainAlign::Between => "justify-between",
        MainAlign::Around => "justify-around",
        MainAlign::Evenly => "justify-evenly",
    }
}

fn items(align: CrossAlign) -> &'static str {
    match align {
        CrossAlign::Start => "items-start",
        CrossAlign::Center => "items-center",
        CrossAlign::End => "items-end",
        CrossAlign::Stretch => "items-stretch",
    }
}

fn wrapping(wrap: StackWrap) -> &'static str {
    match wrap {
        StackWrap::Nowrap => "flex-nowrap",
        StackWrap::Wrap => "flex-wrap",
        StackWrap::WrapReverse => "flex-wrap-reverse",
    }
}

#[component]
pub fn VStack(
    gap: Option<SpacingStep>,
    wrap: Option<StackWrap>,
    padding: Option<SpacingStep>,
    padding_inline: Option<SpacingStep>,
    padding_block_start: Option<SpacingStep>,
    padding_block_end: Option<SpacingStep>,
    height: Option<Length>,
    #[props(default = "div")] r#as: &'static str,
    h_align: Option<CrossAlign>,
    v_align: Option<MainAlign>,
    class: Option<String>,
    style: Option<String>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let class = classes!(
        "flex",
        "flex-col",
        h_align.map(items),
        v_align.map(justify),
        gap.map(space::gap),
        wrap.map(wrapping),
        padding.map(space::p),
        padding_inline.map(space::px),
        padding_block_start.map(space::pt),
        padding_block_end.map(space::pb),
        class,
    );
    stack(r#as, class, height, style, reference, attributes, children)
}

#[component]
pub fn HStack(
    gap: Option<SpacingStep>,
    wrap: Option<StackWrap>,
    padding: Option<SpacingStep>,
    padding_inline: Option<SpacingStep>,
    padding_block_start: Option<SpacingStep>,
    padding_block_end: Option<SpacingStep>,
    height: Option<Length>,
    #[props(default = "div")] r#as: &'static str,
    h_align: Option<MainAlign>,
    v_align: Option<CrossAlign>,
    class: Option<String>,
    style: Option<String>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let class = classes!(
        "flex",
        "flex-row",
        h_align.map(justify),
        v_align.map(items),
        gap.map(space::gap),
        wrap.map(wrapping),
        padding.map(space::p),
        padding_inline.map(space::px),
        padding_block_start.map(space::pt),
        padding_block_end.map(space::pb),
        class,
    );
    stack(r#as, class, height, style, reference, attributes, children)
}

fn stack(
    tag: &'static str,
    class: String,
    height: Option<Length>,
    style: Option<String>,
    reference: Option<ElementRef>,
    mut attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    attributes.push(attribute("class", class));
    attributes.extend(styled([("height", height.as_ref().map(Length::css))], style.as_deref()));
    if let Some(reference) = reference {
        attributes.push(onmounted(reference.mount()));
    }
    tagged(tag, attributes, children)
}

#[component]
pub fn StackItem(
    #[props(default = StackItemSize::Static)] size: StackItemSize,
    #[props(default = "div")] r#as: &'static str,
    class: Option<String>,
    style: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let class = classes!(if size == StackItemSize::Fill { "min-h-0 min-w-0 flex-1" } else { "flex-none" }, class);
    stack(r#as, class, None, style, None, attributes, children)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GridColumns {
    Count(f64),
    Fluid { min_width: f64, max: Option<f64>, repeat: GridRepeat },
}

impl GridColumns {
    pub fn min_width(min_width: f64) -> Self {
        GridColumns::Fluid { min_width, max: None, repeat: GridRepeat::Fill }
    }
}

impl From<i32> for GridColumns {
    fn from(count: i32) -> Self {
        GridColumns::Count(f64::from(count))
    }
}

impl dioxus::core::SuperFrom<i32, SpacingMarker> for Option<GridColumns> {
    fn super_from(count: i32) -> Self {
        Some(GridColumns::from(count))
    }
}

pub fn grid_template(columns: GridColumns, gap_step: Option<SpacingStep>) -> String {
    let (min_width, max, repeat) = match columns {
        GridColumns::Count(count) => return format!("repeat({}, 1fr)", num::to_string(count.max(1.0))),
        GridColumns::Fluid { min_width, max, repeat } => (num::to_string(min_width), max.filter(|max| *max > 0.0), repeat),
    };
    let mode = if repeat == GridRepeat::Fit { "auto-fit" } else { "auto-fill" };
    let Some(max) = max else { return format!("repeat({mode}, minmax(min(100%, {min_width}px), 1fr))") };
    let gap = gap_step.map_or(0.0, |step| step.value() * 4.0);
    let per_column = format!("calc((100% - {}px) / {})", num::to_string((max - 1.0) * gap), num::to_string(max));
    format!("repeat({mode}, minmax(min(100%, max({min_width}px, {per_column})), 1fr))")
}

#[component]
pub fn Grid(
    columns: Option<GridColumns>,
    gap: Option<SpacingStep>,
    column_gap: Option<SpacingStep>,
    row_gap: Option<SpacingStep>,
    align: Option<CrossAlign>,
    class: Option<String>,
    style: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let template = columns.map(|columns| grid_template(columns, column_gap.or(gap)));
    rsx! {
        div {
            class: classes!("grid", gap.map(space::gap), column_gap.map(space::gap_x), row_gap.map(space::gap_y), align.map(items), class),
            ..styled([("grid-template-columns", template)], style.as_deref()),
            ..attributes,
            {children}
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum LayoutArea {
    Header,
    Start,
    Content,
    End,
    Footer,
}

#[derive(Clone, Copy)]
struct LayoutDivider(Signal<bool>);

#[component]
fn LayoutAreaScope(area: LayoutArea, children: Element) -> Element {
    use_context_provider(|| area);
    children
}

#[component]
fn LayoutDividerScope(value: bool, children: Element) -> Element {
    use_provided(value, LayoutDivider);
    children
}

fn use_divider(own: Option<bool>) -> bool {
    let inherited = use_hook(try_consume_context::<LayoutDivider>);
    own.or_else(|| inherited.map(|LayoutDivider(value)| value())).unwrap_or(false)
}

fn inset(step: SpacingStep) -> String {
    px(step.value() * 4.0)
}

fn pad(padding: Option<SpacingStep>) -> (&'static str, Option<String>) {
    ("--_pad", Some(padding.map_or_else(|| "var(--layout-inset, 16px)".to_owned(), inset)))
}

const ALIGNED_INLINE: &str =
    "ps-[max(var(--_pad),calc((100%_-_var(--layout-content-width,100%))/2))] pe-[max(var(--_pad),calc((100%_-_var(--layout-content-width,100%))/2))]";
const FLUSH_BLOCK: &str = "pt-[var(--layout-flush-start,var(--_pad))] pb-[var(--layout-flush-end,var(--_pad))]";

#[component]
pub fn Layout(
    #[props(default = LayoutHeight::Fill)] height: LayoutHeight,
    header: Option<Element>,
    footer: Option<Element>,
    start: Option<Element>,
    end: Option<Element>,
    content: Option<Element>,
    padding: Option<SpacingStep>,
    content_width: Option<Length>,
    default_has_dividers: Option<bool>,
    class: Option<String>,
    style: Option<String>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let own = use_element();
    let root = reference.unwrap_or(own);
    let vars = [
        ("--layout-inset", Some(padding.map_or_else(|| "16px".to_owned(), inset))),
        ("--layout-content-width", Some(content_width.as_ref().map_or_else(|| "100%".to_owned(), Length::css))),
        ("--layout-flush-start", Some("initial".to_owned())),
        ("--layout-flush-end", Some("initial".to_owned())),
    ];
    let tree = rsx! {
        div {
            onmounted: root.mount(),
            class: classes!("flex min-h-0 min-w-0 flex-col", if height == LayoutHeight::Fill { "h-full" } else { "min-h-full" }, class),
            ..styled(vars, style.as_deref()),
            ..attributes,
            LayoutAreaScope { area: LayoutArea::Header, {header} }
            div {
                class: classes!(
                    "flex min-h-0 min-w-0 flex-1 overflow-clip",
                    "[[data-layout-header]:not([data-divider])+&]:[--layout-flush-start:0px]",
                    "[&:has(+[data-layout-footer]:not([data-divider]))]:[--layout-flush-end:0px]",
                ),
                LayoutAreaScope { area: LayoutArea::Start, {start} }
                div { class: "flex min-h-0 min-w-0 flex-1 flex-col",
                    LayoutAreaScope { area: LayoutArea::Content, {content.unwrap_or(children)} }
                }
                LayoutAreaScope { area: LayoutArea::End, {end} }
            }
            LayoutAreaScope { area: LayoutArea::Footer, {footer} }
        }
    };
    match default_has_dividers {
        Some(value) => rsx! {
            LayoutDividerScope { value, {tree} }
        },
        None => tree,
    }
}

#[component]
pub fn LayoutHeader(
    has_divider: Option<bool>,
    padding: Option<SpacingStep>,
    label: Option<String>,
    role: Option<String>,
    class: Option<String>,
    style: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let divider = use_divider(has_divider);
    rsx! {
        div {
            "data-layout-header": "",
            "data-divider": divider.then_some("true"),
            role: role.or_else(|| label.is_some().then(|| "group".to_owned())),
            "aria-label": label,
            class: classes!("flex-none pt-(--_pad) pb-(--_pad)", ALIGNED_INLINE, divider.then_some("border-b-[0.5px] border-edge"), class),
            ..styled([pad(padding)], style.as_deref()),
            ..attributes,
            {children}
        }
    }
}

#[component]
pub fn LayoutFooter(
    has_divider: Option<bool>,
    padding: Option<SpacingStep>,
    label: Option<String>,
    role: Option<String>,
    class: Option<String>,
    style: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let divider = use_divider(has_divider);
    rsx! {
        div {
            "data-layout-footer": "",
            "data-divider": divider.then_some("true"),
            role: role.or_else(|| label.is_some().then(|| "group".to_owned())),
            "aria-label": label,
            class: classes!("flex-none pt-(--_pad) pb-(--_pad)", ALIGNED_INLINE, divider.then_some("border-t-[0.5px] border-edge"), class),
            ..styled([pad(padding)], style.as_deref()),
            ..attributes,
            {children}
        }
    }
}

#[component]
pub fn LayoutContent(
    #[props(default = true)] is_scrollable: bool,
    padding: Option<SpacingStep>,
    label: Option<String>,
    role: Option<String>,
    class: Option<String>,
    style: Option<String>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let own = use_element();
    let root = reference.unwrap_or(own);
    rsx! {
        div {
            onmounted: root.mount(),
            role: role.or_else(|| (label.is_some() && is_scrollable).then(|| "group".to_owned())),
            "aria-label": label,
            class: classes!(
                "box-border min-h-0 min-w-0 flex-1",
                if is_scrollable { "block overflow-auto" } else { "flex flex-col overflow-clip" },
                ALIGNED_INLINE,
                if padding.is_none() { FLUSH_BLOCK } else { "pt-(--_pad) pb-(--_pad)" },
                class,
            ),
            ..styled([pad(padding)], style.as_deref()),
            ..attributes,
            {children}
        }
    }
}

#[component]
pub fn LayoutPanel(
    resizable: Option<ResizableProps>,
    width: Option<Length>,
    #[props(default = true)] is_scrollable: bool,
    #[props(default = false)] has_divider: bool,
    padding: Option<SpacingStep>,
    label: Option<String>,
    role: Option<String>,
    class: Option<String>,
    style: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let area = use_hook(try_consume_context::<LayoutArea>);
    let collapsed = resizable.is_some_and(|region| region.is_collapsed);
    let is_dragging = resizable.is_some_and(|region| region.is_dragging);
    let link = resizable.map(|region| region.link);
    let root = use_element();

    let mut concealing = use_signal(|| collapsed);
    let concealed = collapsed && concealing();
    use_layout((collapsed, link), move || {
        if *concealing.peek() == collapsed {
            return;
        }
        if collapsed
            && root.contains(active_element().as_ref().map(AsRef::as_ref))
            && let Some(handle) = link.and_then(|link| link.handle())
        {
            let _ = handle.focus();
        }
        concealing.set(collapsed);
    });

    let mut entering = use_signal(|| false);
    let mut was_collapsed = use_hook(|| CopyValue::new(collapsed));
    use_layout((collapsed, is_dragging), move || {
        if was_collapsed() && !collapsed && !is_dragging {
            entering.set(true);
        }
        was_collapsed.set(collapsed);
    });

    use_layout(link, move || {
        if let Some(link) = link {
            link.attach_panel(root.get());
        }
    });

    let horizontal = resizable.is_none_or(|region| region.direction != ResizableDirection::Vertical);
    let extent = match resizable {
        None => width.as_ref().map(Length::css),
        Some(_) if collapsed => Some("0px".to_owned()),
        Some(region) => Some(px(region.link.live().unwrap_or(region.size))),
    };
    let (sized, unsized_) = if horizontal { ("width", "height") } else { ("height", "width") };
    rsx! {
        div {
            onmounted: root.mount(),
            role: role.or_else(|| (label.is_some() && is_scrollable).then(|| "group".to_owned())),
            "aria-label": label,
            "aria-hidden": concealed.then_some("true"),
            "inert": concealed.then_some(""),
            "data-collapsed": collapsed.then_some("true"),
            onanimationend: move |event| {
                if event.native_target().is_some_and(|target| Some(target) == root.element()) {
                    entering.set(false);
                }
            },
            class: classes!(
                "box-border min-h-0 min-w-0 flex-none p-(--_pad)",
                if collapsed { "overflow-hidden p-0" } else if is_scrollable { "block overflow-auto" } else { "flex flex-col overflow-clip" },
                (has_divider && area == Some(LayoutArea::Start)).then_some("border-e-[0.5px] border-edge"),
                (has_divider && area == Some(LayoutArea::End)).then_some("border-s-[0.5px] border-edge"),
                entering().then_some(if area == Some(LayoutArea::End) { "animate-panel-beside-in" } else { "animate-fade-in" }),
                "motion-reduce:animate-none",
                class,
            ),
            ..styled([pad(padding), (sized, extent), (unsized_, None)], style.as_deref()),
            ..attributes,
            {children}
        }
    }
}

pub(crate) fn prefers_reduced_motion() -> bool {
    window().match_media("(prefers-reduced-motion: reduce)").ok().flatten().is_some_and(|query| query.matches())
}

pub(crate) fn is_rtl(element: &web_sys::Element) -> bool {
    let style = window().get_computed_style(element).ok().flatten();
    style.and_then(|style| style.get_property_value("direction").ok()).is_some_and(|direction| direction == "rtl")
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
    fn 격자의_열_규칙이_골든과_같다() {
        for case in golden("grids") {
            let columns = match case["count"].as_f64() {
                Some(count) => GridColumns::Count(count),
                None => GridColumns::Fluid {
                    min_width: case["minWidth"].as_f64().unwrap(),
                    max: case["max"].as_f64(),
                    repeat: GridRepeat::parse(case["repeat"].as_str().unwrap()).unwrap(),
                },
            };
            assert_eq!(Some(grid_template(columns, case["gap"].as_f64().map(SpacingStep::from)).as_str()), case["template"].as_str());
        }
    }
}
