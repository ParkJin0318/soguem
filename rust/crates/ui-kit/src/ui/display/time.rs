use jskit::time;
use ui_base::prelude::*;
use web_sys::HtmlElement;

use super::{InkColor, TextLook, ink_class, look_class, weight_class};
use crate::ui::hooks::merged;
use crate::ui::layout::attribute;
use crate::ui::text::TextWeight;

jskit::string_enum! {
    pub enum TimestampFormat {
        Auto = "auto", Relative = "relative", RelativeShort = "relative_short", DateTime = "date_time", DateWeekday = "date_weekday", Time = "time"
    }
    pub enum TimerFormat { Clock = "clock" }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TimestampValue {
    Text(String),
    Seconds(f64),
    Millis(i64),
}

impl TimestampValue {
    pub fn millis(&self) -> Option<i64> {
        match self {
            TimestampValue::Text(text) => time::parse(text),
            TimestampValue::Seconds(seconds) => seconds.is_finite().then_some((seconds * 1000.0) as i64),
            TimestampValue::Millis(millis) => Some(*millis),
        }
    }
}

impl From<&str> for TimestampValue {
    fn from(text: &str) -> Self {
        TimestampValue::Text(text.to_owned())
    }
}

impl From<String> for TimestampValue {
    fn from(text: String) -> Self {
        TimestampValue::Text(text)
    }
}

const WEEK_MS: i64 = 7 * 86_400_000;

fn chosen_format(format: TimestampFormat, millis: i64, now: i64) -> TimestampFormat {
    match format {
        TimestampFormat::Auto if (now - millis).abs() < WEEK_MS => TimestampFormat::Relative,
        TimestampFormat::Auto => TimestampFormat::DateTime,
        TimestampFormat::RelativeShort => TimestampFormat::Relative,
        other => other,
    }
}

fn timestamp_text(millis: i64, format: TimestampFormat, now: i64) -> String {
    match chosen_format(format, millis, now) {
        TimestampFormat::DateTime => long_day_time_text(millis),
        TimestampFormat::DateWeekday => full_day_text(millis),
        TimestampFormat::Time => time_text(millis),
        TimestampFormat::Auto | TimestampFormat::Relative | TimestampFormat::RelativeShort => relative_time_at(millis, now),
    }
}

#[component]
pub fn Timestamp(
    #[props(into)] value: TimestampValue,
    #[props(default = TimestampFormat::Auto)] format: TimestampFormat,
    #[props(default = TextLook::Supporting)] r#type: TextLook,
    #[props(default = InkColor::Secondary)] color: InkColor,
    weight: Option<TextWeight>,
    #[props(default = false)] has_tooltip: bool,
    #[props(default = time::now_ms())] now: i64,
    title: Option<String>,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let millis = value.millis();
    let title = millis.filter(|_| has_tooltip).map(long_day_time_text).or(title);
    let text = millis.map(|millis| timestamp_text(millis, format, now)).unwrap_or_default();
    let all = merged(attributes, [attribute("datetime", millis.map(time::iso)), attribute("title", title)]);
    rsx! {
        time { class: classes!(look_class(r#type), ink_class(color), weight.map(weight_class), "tabular-nums", class), ..all, "{text}" }
    }
}

fn next_paint(elapsed: i64) -> u32 {
    (1000 - elapsed % 1000 + 5) as u32
}

fn paint(node: HtmlElement, origin: i64, timer: ui_base::Timer) {
    let elapsed = (time::now_ms() - origin).max(0);
    let seconds = elapsed / 1000;
    node.set_text_content(Some(&clock_text(seconds as f64)));
    let _ = node.set_attribute("datetime", &format!("PT{seconds}S"));
    timer.set(next_paint(elapsed), move || paint(node, origin, timer));
}

#[component]
pub fn Timer(
    #[props(default = TimerFormat::Clock)] format: TimerFormat,
    start_time: Option<i64>,
    #[props(default = TextLook::Supporting)] r#type: TextLook,
    #[props(default = InkColor::Secondary)] color: InkColor,
    weight: Option<TextWeight>,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let TimerFormat::Clock = format;
    let mounted = use_hook(time::now_ms);
    let origin = start_time.unwrap_or(mounted);
    let element = use_element();
    let timer = use_timer();
    use_layout(origin, move || {
        if let Some(node) = element.get() {
            paint(node, origin, timer);
        }
        move || timer.clear()
    });
    let all = merged(attributes, [onmounted(element.mount())]);
    rsx! {
        time { class: classes!(look_class(r#type), ink_class(color), weight.map(weight_class), "tabular-nums", class), ..all }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 이레가_지나면_날짜로_적는다() {
        let now = 1_800_000_000_000;
        assert_eq!(chosen_format(TimestampFormat::Auto, now - WEEK_MS + 1, now), TimestampFormat::Relative);
        assert_eq!(chosen_format(TimestampFormat::Auto, now - WEEK_MS, now), TimestampFormat::DateTime);
        assert_eq!(chosen_format(TimestampFormat::Auto, now + WEEK_MS - 1, now), TimestampFormat::Relative);
        assert_eq!(chosen_format(TimestampFormat::RelativeShort, 0, now), TimestampFormat::Relative);
        assert_eq!(chosen_format(TimestampFormat::Time, 0, now), TimestampFormat::Time);
    }

    #[test]
    fn 때를_글과_초와_밀리초로_읽는다() {
        assert_eq!(TimestampValue::from("1970-01-01T00:00:01.500Z").millis(), Some(1500));
        assert_eq!(TimestampValue::Seconds(1.5).millis(), Some(1500));
        assert_eq!(TimestampValue::Millis(7).millis(), Some(7));
        assert_eq!(TimestampValue::from("언젠가").millis(), None);
        assert_eq!(TimestampValue::Seconds(f64::NAN).millis(), None);
    }

    #[test]
    fn 다음_초가_막_지난_때에_다시_그린다() {
        assert_eq!(next_paint(0), 1005);
        assert_eq!(next_paint(1999), 6);
    }
}
