use jskit::num;
use ui_base::prelude::*;

use crate::ui::hooks::merged;
use crate::ui::layout::{Length, attribute, styled, taken};

jskit::string_enum! {
    pub enum SpinnerSize { Sm = "sm", Md = "md", Lg = "lg", Xl = "xl" }
    pub enum ProgressVariant { Accent = "accent", Success = "success", Warning = "warning", Error = "error", Neutral = "neutral" }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkeletonRadius {
    None,
    S0,
    S1,
    S2,
    S3,
    S4,
    Rounded,
}

impl From<i32> for SkeletonRadius {
    fn from(step: i32) -> Self {
        match step {
            0 => SkeletonRadius::S0,
            1 => SkeletonRadius::S1,
            2 => SkeletonRadius::S2,
            3 => SkeletonRadius::S3,
            4 => SkeletonRadius::S4,
            _ => panic!("{step} is not a skeleton radius"),
        }
    }
}

fn radius_class(radius: SkeletonRadius) -> Option<&'static str> {
    match radius {
        SkeletonRadius::None | SkeletonRadius::S0 => Some("rounded-none"),
        SkeletonRadius::S1 => Some("rounded-sm"),
        SkeletonRadius::S2 => Some("rounded-md"),
        SkeletonRadius::S3 => None,
        SkeletonRadius::S4 => Some("rounded-lg"),
        SkeletonRadius::Rounded => Some("rounded-full"),
    }
}

#[component]
pub fn Skeleton(
    #[props(default = Length::Css("100%".to_owned()), into)] width: Length,
    #[props(default = Length::Css("100%".to_owned()), into)] height: Length,
    #[props(default = 0)] index: i64,
    #[props(default = SkeletonRadius::S3, into)] radius: SkeletonRadius,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let mut attributes = attributes;
    let label = taken(&mut attributes, "aria-label");
    let mut own = styled(
        [
            ("width", Some(width.css())),
            ("height", Some(height.css())),
            ("animation-delay", Some(format!("{}ms", 300 + 100 * index))),
            ("animation-fill-mode", Some("backwards".to_owned())),
        ],
        None,
    );
    own.push(attribute("role", label.is_some().then(|| "status".to_owned())));
    own.push(attribute("aria-hidden", label.is_none().then(|| "true".to_owned())));
    own.push(attribute("aria-label", label));
    let all = merged(attributes, own);
    rsx! {
        span { class: classes!("ui-skeleton motion-reduce:animate-none", radius_class(radius), class), ..all }
    }
}

fn spinner_class(size: SpinnerSize) -> &'static str {
    match size {
        SpinnerSize::Sm => "size-2.5",
        SpinnerSize::Md => "size-3.5",
        SpinnerSize::Lg => "size-4.5",
        SpinnerSize::Xl => "size-7",
    }
}

#[component]
pub fn Spinner(
    #[props(default = SpinnerSize::Md)] size: SpinnerSize,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let mut attributes = attributes;
    let label = taken(&mut attributes, "aria-label").unwrap_or_else(|| t!("Loading"));
    rsx! {
        span { role: "progressbar", "aria-label": label, class: classes!("ui-spinner motion-reduce:animate-none", spinner_class(size), class), ..attributes }
    }
}

fn progress_tone(variant: ProgressVariant) -> Option<&'static str> {
    match variant {
        ProgressVariant::Neutral => None,
        ProgressVariant::Error => Some("danger"),
        other => Some(other.as_str()),
    }
}

fn progress_ratio(value: f64, max: f64) -> f64 {
    if max > 0.0 && value.is_finite() { (value / max).clamp(0.0, 1.0) } else { 0.0 }
}

#[component]
pub fn ProgressBar(
    #[props(default = 0.0, into)] value: f64,
    #[props(default = 100.0, into)] max: f64,
    label: String,
    #[props(default = false)] is_label_hidden: bool,
    #[props(default = ProgressVariant::Accent)] variant: ProgressVariant,
    class: Option<String>,
    style: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let label_id = use_id();
    let ratio = num::to_string(progress_ratio(value, max));
    let bar = |name: Option<String>, named_by: Option<String>, class: Option<String>, attributes: Vec<Attribute>| {
        rsx! {
            div {
                role: "progressbar",
                "aria-label": name,
                "aria-labelledby": named_by,
                "aria-valuenow": num::to_string(value),
                "aria-valuemin": "0",
                "aria-valuemax": num::to_string(max),
                "data-tone": progress_tone(variant),
                class: classes!("ui-progress h-[var(--progress-height,4px)]", class),
                ..attributes,
                span { style: "--ui-progress: {ratio}" }
            }
        }
    };
    let all = merged(attributes, styled([], style.as_deref()));
    if is_label_hidden {
        return bar(Some(label), None, class, all);
    }
    let bar = bar(None, Some(label_id.clone()), None, Vec::new());
    rsx! {
        div { class: classes!("flex min-w-0 flex-col gap-1", class), ..all,
            span { id: "{label_id}", class: "text-meta text-ink-secondary", "{label}" }
            {bar}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 나아간_몫은_영과_하나_사이다() {
        assert_eq!(progress_ratio(25.0, 100.0), 0.25);
        assert_eq!(progress_ratio(-5.0, 100.0), 0.0);
        assert_eq!(progress_ratio(300.0, 100.0), 1.0);
        assert_eq!(progress_ratio(1.0, 0.0), 0.0);
        assert_eq!(progress_ratio(f64::NAN, 100.0), 0.0);
        assert_eq!(progress_ratio(f64::INFINITY, 100.0), 0.0);
    }
}
