use jskit::Num;
use serde::Serialize;
use shared_content::wiki::{WIKI_GRAPH_LIMITS, WikiGraphLimit, WikiGraphSettings};
use ui_base::prelude::*;
use ui_kit::ui::{
    Card, ChevronPosition, Collapsible, CollapsibleGroup, CollapsibleGroupType, ControlSize, EntryAnimationPreset, ItemDensity, LabelPosition, LabelSpacing,
    SurfaceElevation, Switch, Text, TextColor, TextType, TextWeight, use_animated_layout, use_entry_animation,
};
use ui_kit::{IconButton, Size, Slider, TextField, icons};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct GraphSections {
    pub filter: bool,
    pub display: bool,
    pub forces: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct GraphPanelState {
    pub open: bool,
    pub sections: GraphSections,
}

pub const DEFAULT_GRAPH_PANEL: GraphPanelState = GraphPanelState { open: false, sections: GraphSections { filter: false, display: false, forces: false } };

const FILTER: &str = "filter";
const DISPLAY: &str = "display";
const FORCES: &str = "forces";

impl GraphSections {
    pub(crate) fn opened(self) -> Vec<String> {
        [(FILTER, self.filter), (DISPLAY, self.display), (FORCES, self.forces)].into_iter().filter(|(_, open)| *open).map(|(id, _)| id.to_owned()).collect()
    }

    pub(crate) fn of(opened: &[String]) -> Self {
        let has = |id: &str| opened.iter().any(|opened| opened == id);
        GraphSections { filter: has(FILTER), display: has(DISPLAY), forces: has(FORCES) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphSlider {
    TextFade,
    NodeSize,
    LineSize,
    CenterStrength,
    RepelStrength,
    LinkStrength,
    LinkDistance,
}

impl GraphSlider {
    fn limit(self) -> WikiGraphLimit {
        match self {
            GraphSlider::TextFade => WIKI_GRAPH_LIMITS.text_fade_multiplier,
            GraphSlider::NodeSize => WIKI_GRAPH_LIMITS.node_size_multiplier,
            GraphSlider::LineSize => WIKI_GRAPH_LIMITS.line_size_multiplier,
            GraphSlider::CenterStrength => WIKI_GRAPH_LIMITS.center_strength,
            GraphSlider::RepelStrength => WIKI_GRAPH_LIMITS.repel_strength,
            GraphSlider::LinkStrength => WIKI_GRAPH_LIMITS.link_strength,
            GraphSlider::LinkDistance => WIKI_GRAPH_LIMITS.link_distance,
        }
    }

    fn slot(self, settings: &mut WikiGraphSettings) -> &mut Num {
        match self {
            GraphSlider::TextFade => &mut settings.text_fade_multiplier,
            GraphSlider::NodeSize => &mut settings.node_size_multiplier,
            GraphSlider::LineSize => &mut settings.line_size_multiplier,
            GraphSlider::CenterStrength => &mut settings.center_strength,
            GraphSlider::RepelStrength => &mut settings.repel_strength,
            GraphSlider::LinkStrength => &mut settings.link_strength,
            GraphSlider::LinkDistance => &mut settings.link_distance,
        }
    }

    fn value(self, settings: &WikiGraphSettings) -> f64 {
        match self {
            GraphSlider::TextFade => settings.text_fade_multiplier.0,
            GraphSlider::NodeSize => settings.node_size_multiplier.0,
            GraphSlider::LineSize => settings.line_size_multiplier.0,
            GraphSlider::CenterStrength => settings.center_strength.0,
            GraphSlider::RepelStrength => settings.repel_strength.0,
            GraphSlider::LinkStrength => settings.link_strength.0,
            GraphSlider::LinkDistance => settings.link_distance.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum GraphChange {
    Search(String),
    HideUnresolved(bool),
    ShowOrphans(bool),
    ShowArrow(bool),
    Slide(GraphSlider, f64),
}

impl GraphChange {
    pub(crate) fn apply(self, settings: &mut WikiGraphSettings) {
        match self {
            GraphChange::Search(search) => settings.search = search,
            GraphChange::HideUnresolved(hide) => settings.hide_unresolved = hide,
            GraphChange::ShowOrphans(show) => settings.show_orphans = show,
            GraphChange::ShowArrow(show) => settings.show_arrow = show,
            GraphChange::Slide(slider, value) => *slider.slot(settings) = Num(value),
        }
    }
}

#[component]
pub fn GraphControls(
    settings: WikiGraphSettings,
    panel: GraphPanelState,
    on_change: EventHandler<GraphChange>,
    on_panel: EventHandler<GraphPanelState>,
    on_reset: EventHandler<()>,
    #[props(default)] searching: bool,
) -> Element {
    if !panel.open {
        return rsx! {};
    }
    rsx! {
        GraphPanel { settings, panel, on_change, on_panel, on_reset, searching }
    }
}

#[component]
fn GraphSetting(slider: GraphSlider, label: String, value: f64, on_change: EventHandler<GraphChange>) -> Element {
    let WikiGraphLimit { min, max, step } = slider.limit();
    rsx! {
        div { class: "graph-setting", "data-slider": "true",
            Text { r#type: TextType::Supporting, color: TextColor::Secondary, "{label}" }
            Slider { label, min, max, step, value, on_change: move |value| on_change.call(GraphChange::Slide(slider, value)) }
        }
    }
}

#[component]
fn GraphToggle(label: String, checked: bool, on_change: EventHandler<bool>) -> Element {
    rsx! {
        Switch {
            size: ControlSize::Sm,
            width: "100%",
            label_position: LabelPosition::Start,
            label_spacing: LabelSpacing::Spread,
            label,
            value: checked,
            on_change,
        }
    }
}

#[component]
fn GraphPanel(
    settings: WikiGraphSettings,
    panel: GraphPanelState,
    on_change: EventHandler<GraphChange>,
    on_panel: EventHandler<GraphPanelState>,
    on_reset: EventHandler<()>,
    searching: bool,
) -> Element {
    let entry = use_entry_animation(EntryAnimationPreset::SlideDown);
    let scroll = use_element();
    let animated_layout = use_animated_layout(scroll);
    let slider = |slider: GraphSlider, label: String| {
        let value = slider.value(&settings);
        rsx! {
            GraphSetting { slider, label, value, on_change }
        }
    };
    let section = |id: &str, title: String, children: Element| {
        rsx! {
            Collapsible {
                value: id.to_owned(),
                animated_layout,
                trigger: rsx! {
                    Text { r#type: TextType::Label, color: TextColor::Inherit, "{title}" }
                },
                div { class: "graph-section-body", {children} }
            }
        }
    };
    let filters = rsx! {
        TextField {
            size: Size::Sm,
            placeholder: t!("Search by meaning (2+ characters)"),
            value: settings.search.clone(),
            on_change: move |search| on_change.call(GraphChange::Search(search)),
            pending: searching,
        }
        GraphToggle {
            label: t!("Existing files only"),
            checked: settings.hide_unresolved,
            on_change: move |hide| on_change.call(GraphChange::HideUnresolved(hide)),
        }
        GraphToggle {
            label: t!("Orphans"),
            checked: settings.show_orphans,
            on_change: move |show| on_change.call(GraphChange::ShowOrphans(show)),
        }
    };
    let display = rsx! {
        GraphToggle {
            label: t!("Arrows"),
            checked: settings.show_arrow,
            on_change: move |show| on_change.call(GraphChange::ShowArrow(show)),
        }
        {slider(GraphSlider::TextFade, t!("Text fade threshold"))}
        {slider(GraphSlider::NodeSize, t!("Node size"))}
        {slider(GraphSlider::LineSize, t!("Link thickness"))}
    };
    let forces = rsx! {
        {slider(GraphSlider::CenterStrength, t!("Center force"))}
        {slider(GraphSlider::RepelStrength, t!("Repel force"))}
        {slider(GraphSlider::LinkStrength, t!("Link force"))}
        {slider(GraphSlider::LinkDistance, t!("Link distance"))}
    };
    rsx! {
        Card {
            elevation: SurfaceElevation::Med,
            padding: 0,
            class: classes!("graph-controls", entry),
            role: "region",
            "aria-label": t!("Graph settings"),
            div { class: "graph-controls-head",
                Text { r#type: TextType::Body, weight: TextWeight::Semibold, {t!("Graph settings")} }
                span { class: "graph-controls-actions",
                    IconButton { label: t!("Restore default settings."), on_click: move |_| on_reset.call(()), icons::RotateCcw { size: 16 } }
                    IconButton {
                        label: t!("Close graph settings."),
                        on_click: move |_| on_panel.call(GraphPanelState { open: false, ..panel }),
                        icons::X { size: 16 }
                    }
                }
            }
            div { class: "graph-controls-scroll", onmounted: scroll.mount(),
                CollapsibleGroup {
                    r#type: CollapsibleGroupType::Multiple,
                    value: panel.sections.opened(),
                    on_change: move |opened: Vec<String>| on_panel.call(GraphPanelState { sections: GraphSections::of(&opened), ..panel }),
                    has_dividers: true,
                    density: ItemDensity::Balanced,
                    chevron_position: ChevronPosition::End,
                    {section(FILTER, t!("Filters"), filters)}
                    {section(DISPLAY, t!("Display"), display)}
                    {section(FORCES, t!("Forces"), forces)}
                }
            }
        }
    }
}
