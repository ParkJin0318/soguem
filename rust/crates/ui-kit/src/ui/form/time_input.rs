use jskit::text;
use ui_base::NativeEvent;
use ui_base::prelude::*;

use super::ControlSize;
use super::text_input::TextInput;
use crate::ui::hooks::emit;
use crate::ui::layout::Length;

jskit::string_enum! {
    pub enum HourFormat { H12 = "12h", H24 = "24h" }
}

const DAY_SECONDS: i64 = 24 * 60 * 60;

fn two_digits(part: &str) -> Option<i64> {
    (part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_digit())).then(|| part.parse().ok()).flatten()
}

fn iso_seconds(value: &str) -> Option<i64> {
    let parts: Vec<i64> = value.split(':').map(two_digits).collect::<Option<_>>()?;
    let (hours, minutes, seconds) = match parts[..] {
        [hours, minutes] => (hours, minutes, 0),
        [hours, minutes, seconds] => (hours, minutes, seconds),
        _ => return None,
    };
    (hours < 24 && minutes < 60 && seconds < 60).then_some(hours * 3600 + minutes * 60 + seconds)
}

fn to_iso(total: i64, with_seconds: bool) -> String {
    let (hours, minutes, seconds) = (total / 3600, total % 3600 / 60, total % 60);
    if with_seconds || seconds != 0 { format!("{hours:02}:{minutes:02}:{seconds:02}") } else { format!("{hours:02}:{minutes:02}") }
}

fn typed_clock(total: i64, hour_format: HourFormat) -> String {
    let (hours, minutes, seconds) = (total / 3600, total % 3600 / 60, total % 60);
    let seconds = if seconds == 0 { String::new() } else { format!(":{seconds:02}") };
    if hour_format == HourFormat::H24 {
        return format!("{hours:02}:{minutes:02}{seconds}");
    }
    let clock = format!("{}:{minutes:02}{seconds}", if hours % 12 == 0 { 12 } else { hours % 12 });
    if hours < 12 { t!("{clock} AM", clock = clock) } else { t!("{clock} PM", clock = clock) }
}

fn period_marker(rest: &[char]) -> Option<(usize, bool)> {
    match rest {
        ['오', '전', ..] => return Some((2, false)),
        ['오', '후', ..] => return Some((2, true)),
        _ => {}
    }
    let is_afternoon = match rest.first()? {
        'a' => false,
        'p' => true,
        _ => return None,
    };
    let mut at = 1;
    if rest.get(at) == Some(&'.') {
        at += 1;
    }
    if rest.get(at).is_some_and(|character| text::is_space(*character)) {
        at += 1;
    }
    if rest.get(at) != Some(&'m') {
        return None;
    }
    at += 1;
    Some((if rest.get(at) == Some(&'.') { at + 1 } else { at }, is_afternoon))
}

fn digits(part: &str, most: usize) -> bool {
    (1..=most).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit())
}

fn parse_time(input: &str) -> Option<i64> {
    let lowered: Vec<char> = text::trim(input).to_lowercase().chars().collect();
    let mut is_afternoon = None;
    let mut clock = String::new();
    let mut at = 0;
    while at < lowered.len() {
        if let Some((length, afternoon)) = period_marker(&lowered[at..]) {
            is_afternoon = Some(afternoon);
            at += length;
            continue;
        }
        match lowered[at] {
            '시' | '.' => clock.push(':'),
            '분' | '초' => {}
            character if text::is_space(character) => {}
            character => clock.push(character),
        }
        at += 1;
    }
    let parts: Vec<&str> = clock.trim_end_matches(':').split(':').collect();
    let (mut hours, minutes, seconds): (i64, i64, i64) = match parts[..] {
        [alone] if digits(alone, 4) => match alone.len() {
            0..=2 => (alone.parse().ok()?, 0, 0),
            length => (alone[..length - 2].parse().ok()?, alone[length - 2..].parse().ok()?, 0),
        },
        [hours, minutes] if digits(hours, 2) && digits(minutes, 2) => (hours.parse().ok()?, minutes.parse().ok()?, 0),
        [hours, minutes, seconds] if digits(hours, 2) && digits(minutes, 2) && digits(seconds, 2) => {
            (hours.parse().ok()?, minutes.parse().ok()?, seconds.parse().ok()?)
        }
        _ => return None,
    };
    if let Some(is_afternoon) = is_afternoon {
        if !(1..=12).contains(&hours) {
            return None;
        }
        hours = hours % 12 + if is_afternoon { 12 } else { 0 };
    }
    (hours <= 23 && minutes <= 59 && seconds <= 59).then_some(hours * 3600 + minutes * 60 + seconds)
}

fn stepped_time(base: i64, direction: i64, increment: i64) -> i64 {
    (base + direction * increment.max(1) * 60).rem_euclid(DAY_SECONDS)
}

#[component]
pub fn TimeInput(
    label: String,
    #[props(default = false)] is_label_hidden: bool,
    description: Option<Element>,
    container_class_name: Option<String>,
    class: Option<String>,
    #[props(default = HourFormat::H12)] hour_format: HourFormat,
    #[props(default = 1)] increment: i64,
    value: Option<String>,
    on_change: Option<EventHandler<Option<String>>>,
    #[props(default = false)] is_disabled: bool,
    #[props(default = ControlSize::Md)] size: ControlSize,
    width: Option<Length>,
    placeholder: Option<String>,
    #[props(default = false)] has_seconds: bool,
) -> Element {
    let mut draft = use_signal(|| None::<String>);
    let committed = value.as_deref().and_then(iso_seconds);
    let shown = committed.map(|seconds| typed_clock(seconds, hour_format)).unwrap_or_default();

    let commit = {
        let (value, shown) = (value.clone(), shown.clone());
        move || {
            let text = draft.peek().clone();
            if text.is_some() {
                draft.set(None);
            }
            let Some(text) = text.filter(|text| *text != shown) else { return };
            if text::trim(&text).is_empty() {
                if value.is_some() {
                    emit(on_change, None);
                }
                return;
            }
            let Some(parsed) = parse_time(&text) else { return };
            let next = Some(to_iso(parsed, has_seconds));
            if next != value {
                emit(on_change, next);
            }
        }
    };
    let mut step = move |direction: i64| {
        let base = draft.peek().as_deref().and_then(parse_time).or(committed).unwrap_or(0);
        draft.set(None);
        emit(on_change, Some(to_iso(stepped_time(base, direction, increment), has_seconds)));
    };
    let on_key_down = {
        let (mut commit, shown) = (commit.clone(), shown.clone());
        move |event: KeyboardEvent| {
            if event.is_composing() {
                return;
            }
            match event.key() {
                Key::Enter => {
                    event.prevent_default();
                    commit();
                }
                Key::ArrowUp => {
                    event.prevent_default();
                    step(1);
                }
                Key::ArrowDown => {
                    event.prevent_default();
                    step(-1);
                }
                Key::Escape if draft.peek().as_ref().is_some_and(|draft| *draft != shown) => {
                    event.prevent_default();
                    event.halt();
                    draft.set(None);
                }
                _ => {}
            }
        }
    };
    let on_blur = {
        let mut commit = commit;
        move |_: FocusEvent| commit()
    };
    let hint = placeholder.unwrap_or_else(|| if hour_format == HourFormat::H12 { t!("9:00 AM") } else { "09:00".to_owned() });
    rsx! {
        TextInput {
            label,
            is_label_hidden,
            value: draft().unwrap_or(shown),
            on_change: move |text| draft.set(Some(text)),
            placeholder: hint,
            is_disabled,
            has_spell_check: false,
            autocomplete: "off",
            size,
            width,
            description,
            container_class_name,
            class,
            control_class_name: "tabular-nums",
            on_blur,
            on_key_down,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 시각_글을_여러_꼴로_읽는다() {
        let read = |text: &str| parse_time(text).map(|seconds| to_iso(seconds, false));
        assert_eq!(read("9").as_deref(), Some("09:00"));
        assert_eq!(read("930").as_deref(), Some("09:30"));
        assert_eq!(read("오후 3시 20분").as_deref(), Some("15:20"));
        assert_eq!(read("3:20 P. M.").as_deref(), Some("15:20"));
        assert_eq!(read("12am").as_deref(), Some("00:00"));
        assert_eq!(read("7시").as_deref(), Some("07:00"));
        assert_eq!(read("1:2:3").as_deref(), Some("01:02:03"));
        assert_eq!(read("13pm"), None);
        assert_eq!(read("24:00"), None);
        assert_eq!(read(""), None);
        assert_eq!(read("곧"), None);
    }

    #[test]
    fn 시각의_읽기와_쓰기가_골든과_같다() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/times.json");
        let golden: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let list = |name: &str| golden[name].as_array().filter(|list| !list.is_empty()).unwrap().clone();
        for case in list("parsed") {
            let input = case["input"].as_str().unwrap();
            assert_eq!(parse_time(input), case["seconds"].as_i64(), "{input:?}");
        }
        for case in list("stored") {
            let value = case["value"].as_str().unwrap();
            assert_eq!(iso_seconds(value), case["seconds"].as_i64(), "{value:?}");
        }
        for case in list("shown") {
            let total = case["total"].as_i64().unwrap();
            let shown = [typed_clock(total, HourFormat::H12), typed_clock(total, HourFormat::H24), to_iso(total, false), to_iso(total, true)];
            assert_eq!(shown.each_ref().map(|text| Some(text.as_str())), ["h12", "h24", "iso", "isoSeconds"].map(|name| case[name].as_str()), "{total}");
        }
    }

    #[test]
    fn 화살표는_자정을_넘어_돈다() {
        assert_eq!(stepped_time(0, -1, 15), DAY_SECONDS - 900);
        assert_eq!(stepped_time(DAY_SECONDS - 60, 1, 1), 0);
        assert_eq!(stepped_time(3600, 1, 0), 3660);
    }

    #[test]
    fn 저장된_시각만_받는다() {
        assert_eq!(iso_seconds("09:30"), Some(34_200));
        assert_eq!(iso_seconds("09:30:05"), Some(34_205));
        assert_eq!(iso_seconds("9:30"), None);
        assert_eq!(iso_seconds("24:00"), None);
        assert_eq!(iso_seconds("09:30:"), None);
    }
}
