use indexmap::IndexMap;
use ui_base::icons::{Check, ChevronLeft, ChevronRight};
use ui_base::prelude::*;

use crate::ui::button::{ButtonSize, IconButton};
use crate::ui::hooks::emit;
use crate::ui::layout::use_provided;

jskit::string_enum! {
    pub enum StepperDensity { Compact = "compact", Balanced = "balanced", Spacious = "spacious" }
    pub enum StepperIndicatorPosition { Separated = "separated", OnTrack = "on-track" }
    pub enum StepperCollapsedVariant { WithLabelAndControls = "withLabelAndControls", WithLabel = "withLabel", HiddenLabel = "hiddenLabel" }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepperHorizontalOptions {
    pub minimum_step_width: f64,
    pub collapsed_variant: StepperCollapsedVariant,
}

#[derive(Clone, PartialEq)]
struct StepperState {
    active: i64,
    density: StepperDensity,
    on_track: bool,
    compact: bool,
    on_step_click: Option<EventHandler<i64>>,
}

#[derive(Clone, Debug, PartialEq)]
struct StepInfo {
    step: i64,
    label: String,
    is_disabled: bool,
}

#[derive(Clone, Copy)]
struct StepperScope(Signal<StepperState>);

#[derive(Clone, Copy)]
struct StepsScope(Signal<IndexMap<String, StepInfo>>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Progress {
    Done,
    Current,
    Todo,
}

fn progress_of(step: i64, active: i64) -> Progress {
    match step.cmp(&active) {
        std::cmp::Ordering::Less => Progress::Done,
        std::cmp::Ordering::Equal => Progress::Current,
        std::cmp::Ordering::Greater => Progress::Todo,
    }
}

fn step_neighbours(active: i64, count: i64, is_enabled: impl Fn(i64) -> bool) -> (Option<i64>, Option<i64>) {
    let previous = (0..active.min(count)).map(|at| active - 1 - at).find(|index| is_enabled(*index));
    let next = (active + 1..count).find(|index| is_enabled(*index));
    (previous, next)
}

fn density_class(density: StepperDensity) -> &'static str {
    match density {
        StepperDensity::Compact => "gap-1 py-0.5",
        StepperDensity::Balanced => "gap-1.5 py-1",
        StepperDensity::Spacious => "gap-2 py-2",
    }
}

fn track_class(progress: Progress) -> &'static str {
    match progress {
        Progress::Done => "bg-ink-secondary",
        Progress::Current => "bg-accent",
        Progress::Todo => "bg-[color-mix(in_srgb,var(--color-ink)_10%,transparent)]",
    }
}

fn label_class(progress: Progress) -> &'static str {
    match progress {
        Progress::Done => "text-ink-secondary",
        Progress::Current => "font-medium text-ink",
        Progress::Todo => "text-ink-tertiary",
    }
}

#[component]
pub fn Stepper(
    active_step: i64,
    label: Option<String>,
    #[props(default = StepperDensity::Balanced)] density: StepperDensity,
    on_step_click: Option<EventHandler<i64>>,
    #[props(default = StepperIndicatorPosition::Separated)] indicator_position: StepperIndicatorPosition,
    horizontal_options: Option<StepperHorizontalOptions>,
    class: Option<String>,
    children: Element,
) -> Element {
    let steps = use_signal(IndexMap::<String, StepInfo>::new);
    use_context_provider(|| StepsScope(steps));
    let root = use_element();
    let mut width = use_signal(|| None::<f64>);
    use_resize(root, move |next, _| {
        if *width.peek() != Some(next) {
            width.set(Some(next));
        }
    });

    let known = steps.read();
    let count = known.len() as i64;
    let step_at = |index: i64| known.values().find(|info| info.step == index);
    let minimum = horizontal_options.map_or(112.0, |options| options.minimum_step_width);
    let variant = horizontal_options.map_or(StepperCollapsedVariant::WithLabelAndControls, |options| options.collapsed_variant);
    let compact = width().is_some_and(|width| count > 0 && width / (count as f64) < minimum);
    use_provided(
        StepperState { active: active_step, density, on_track: indicator_position == StepperIndicatorPosition::OnTrack, compact, on_step_click },
        StepperScope,
    );
    let current = step_at(active_step.min(count - 1)).filter(|_| compact && variant != StepperCollapsedVariant::HiddenLabel);
    let (previous, next) = step_neighbours(active_step, count, |index| !step_at(index).is_some_and(|info| info.is_disabled));
    let has_controls = variant == StepperCollapsedVariant::WithLabelAndControls && on_step_click.is_some();
    let go = move |to: Option<i64>| {
        if let Some(to) = to {
            emit(on_step_click, to);
        }
    };

    rsx! {
        div { onmounted: root.mount(), class: classes!("min-w-0", class),
            ol {
                "aria-label": label.unwrap_or_else(|| t!("Progress")),
                class: classes!("m-0 flex w-full min-w-0 list-none p-0", if compact { "gap-1" } else { "gap-2" }),
                {children}
            }
            if let Some(current) = current {
                div { class: "mt-1.5 flex min-w-0 items-center gap-2 text-body",
                    span { class: "flex-none tabular-nums text-ink-tertiary",
                        {(active_step + 1).min(count).to_string()}
                        "/"
                        {count.to_string()}
                    }
                    span { class: "min-w-0 flex-1 truncate font-medium text-ink",
                        {if active_step >= count { t!("All done") } else { current.label.clone() }}
                    }
                    if has_controls {
                        span { class: "flex flex-none items-center gap-0.5",
                            IconButton {
                                label: t!("Previous step"),
                                size: ButtonSize::Xs,
                                icon: rsx! { ChevronLeft { size: 16 } },
                                is_disabled: previous.is_none(),
                                on_click: move |_| go(previous),
                            }
                            IconButton {
                                label: t!("Next step"),
                                size: ButtonSize::Xs,
                                icon: rsx! { ChevronRight { size: 16 } },
                                is_disabled: next.is_none(),
                                on_click: move |_| go(next),
                            }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
pub enum StepIndicator {
    Auto,
    Number,
    None,
    Node(Element),
}

impl From<Element> for StepIndicator {
    fn from(element: Element) -> Self {
        StepIndicator::Node(element)
    }
}

#[component]
pub fn Step(
    step: i64,
    label: String,
    description: Option<String>,
    #[props(default = false)] is_disabled: bool,
    #[props(default = StepIndicator::Auto, into)] indicator: StepIndicator,
) -> Element {
    let steps = use_hook(try_consume_context::<StepsScope>);
    let scope = use_hook(try_consume_context::<StepperScope>);
    let id = use_id();
    let info = StepInfo { step, label: label.clone(), is_disabled };
    use_layout(info.clone(), move || {
        let mut steps = steps?.0;
        steps.write().insert(id.clone(), info);
        Some(move || {
            if let Ok(mut steps) = steps.try_write() {
                steps.shift_remove(&id);
            }
        })
    });

    let stepper = scope
        .map_or(StepperState { active: 0, density: StepperDensity::Balanced, on_track: false, compact: false, on_step_click: None }, |scope| scope.0.cloned());
    let progress = progress_of(step, stepper.active);
    let aria_current = (progress == Progress::Current).then_some("step");
    if stepper.compact {
        return rsx! {
            li { class: classes!("flex min-w-0 flex-1 items-center", is_disabled.then_some("opacity-50")), "aria-current": aria_current,
                span { "aria-hidden": "true", class: classes!("block h-0.5 w-full rounded-full", track_class(progress)) }
                span { class: "sr-only",
                    "{label}"
                    if progress == Progress::Done {
                        {t!(" · Done")}
                    }
                }
            }
        };
    }

    let is_node = matches!(indicator, StepIndicator::Node(_));
    let mark_class = classes!(
        "flex size-4 flex-none items-center justify-center rounded-full text-key font-medium leading-none tabular-nums",
        match progress {
            _ if is_node => "bg-control text-ink-secondary",
            Progress::Current => "bg-accent text-accent-ink",
            Progress::Done => "bg-control text-ink-secondary",
            Progress::Todo => "text-ink-tertiary inset-ring-1 inset-ring-line",
        },
    );
    let inner = match indicator {
        StepIndicator::None => None,
        StepIndicator::Node(element) => Some(element),
        StepIndicator::Auto if progress == Progress::Done => Some(rsx! { Check { size: 12 } }),
        StepIndicator::Auto | StepIndicator::Number => Some(rsx! { "{step + 1}" }),
    };
    let mark = inner.map(|inner| rsx! { span { "aria-hidden": (!is_node).then_some("true"), class: mark_class, {inner} } });
    let track = rsx! {
        span {
            "aria-hidden": "true",
            class: classes!("block h-0.5 rounded-full", track_class(progress), if stepper.on_track { "min-w-0 flex-1" } else { "w-full" }),
        }
    };
    let (head, own_mark) =
        if stepper.on_track { (rsx! { span { class: "flex w-full min-w-0 items-center gap-2", {mark} {track} } }, None) } else { (track, mark) };
    let on_step_click = stepper.on_step_click;
    let is_pressable = on_step_click.is_some();
    let body = rsx! {
        {head}
        span { class: "flex min-w-0 items-center gap-2",
            {own_mark}
            span { class: "flex min-w-0 flex-col",
                span {
                    class: classes!(
                        "truncate text-body",
                        label_class(progress),
                        (is_pressable && progress != Progress::Current).then_some("group-hover:text-ink"),
                    ),
                    "{label}"
                }
                if let Some(description) = description.filter(|description| !description.is_empty()) {
                    span { class: "truncate text-meta text-ink-tertiary", "{description}" }
                }
            }
            if progress == Progress::Done {
                span { class: "sr-only", {tc!("display", "Done")} }
            }
        }
    };
    let look = classes!("group flex min-w-0 flex-1 flex-col text-start", density_class(stepper.density), is_disabled.then_some("opacity-50"));
    rsx! {
        li { class: "flex min-w-0 flex-1", "aria-current": aria_current,
            if is_pressable {
                button {
                    r#type: "button",
                    "aria-disabled": is_disabled.then_some("true"),
                    onclick: move |_| {
                        if !is_disabled {
                            emit(on_step_click, step);
                        }
                    },
                    class: classes!(
                        look,
                        "rounded-md transition-colors duration-(--duration-hover) motion-reduce:transition-none",
                        is_disabled.then_some("cursor-not-allowed"),
                    ),
                    {body}
                }
            } else {
                div { class: look, {body} }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 앞뒤_단계는_막힌_곳을_건너뛴다() {
        assert_eq!(step_neighbours(2, 5, |_| true), (Some(1), Some(3)));
        assert_eq!(step_neighbours(2, 5, |index| index != 1 && index != 3), (Some(0), Some(4)));
        assert_eq!(step_neighbours(0, 3, |_| true), (None, Some(1)));
        assert_eq!(step_neighbours(3, 3, |_| true), (Some(2), None));
        assert_eq!(step_neighbours(2, 3, |index| index == 2), (None, None));
        assert_eq!(step_neighbours(0, 0, |_| true), (None, None));
    }

    #[test]
    fn 지금_단계를_기준으로_나뉜다() {
        assert_eq!(progress_of(0, 1), Progress::Done);
        assert_eq!(progress_of(1, 1), Progress::Current);
        assert_eq!(progress_of(2, 1), Progress::Todo);
    }
}
