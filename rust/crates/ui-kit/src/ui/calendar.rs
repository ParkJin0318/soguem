use jskit::intl::{DateOptions, Style};
use jskit::time;
use ui_base::prelude::*;

use super::button::{ButtonSize, IconButton};
use crate::icons::{ChevronLeft, ChevronRight};

pub type ISODateString = String;

jskit::string_enum! {
    pub enum WeekdayName { Sun = "sun", Mon = "mon", Tue = "tue", Wed = "wed", Thu = "thu", Fri = "fri", Sat = "sat" }
}

fn short_name(weekday: i64) -> String {
    match weekday {
        0 => t!("Su"),
        1 => t!("Mo"),
        2 => t!("Tu"),
        3 => t!("We"),
        4 => t!("Th"),
        5 => t!("Fr"),
        _ => t!("Sa"),
    }
}

fn long_name(weekday: i64) -> String {
    match weekday {
        0 => t!("Sunday"),
        1 => t!("Monday"),
        2 => t!("Tuesday"),
        3 => t!("Wednesday"),
        4 => t!("Thursday"),
        5 => t!("Friday"),
        _ => t!("Saturday"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CalendarDay {
    pub year: i64,
    pub month: i64,
    pub day: i64,
}

fn serial_of(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year - 719_468
}

impl CalendarDay {
    pub fn new(year: i64, month: i64, day: i64) -> Self {
        let year = if (0..=99).contains(&year) { year + 1900 } else { year };
        let months = year * 12 + month - 1;
        Self::from_serial(serial_of(months.div_euclid(12), months.rem_euclid(12) + 1, 1) + day - 1)
    }

    fn from_serial(serial: i64) -> Self {
        let shifted = serial + 719_468;
        let era = shifted.div_euclid(146_097);
        let day_of_era = shifted.rem_euclid(146_097);
        let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let shifted_month = (5 * day_of_year + 2) / 153;
        let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 };
        CalendarDay { year: year_of_era + era * 400 + i64::from(month <= 2), month, day: day_of_year - (153 * shifted_month + 2) / 5 + 1 }
    }

    pub fn parse(value: &str) -> Self {
        let mut parts = value.split('-').map(|part| part.trim().parse::<i64>().ok());
        let mut next = |fallback: i64| parts.next().flatten().unwrap_or(fallback);
        Self::new(next(1970), next(1), next(1))
    }

    pub fn today() -> Self {
        let now = time::here(time::now_ms());
        CalendarDay { year: i64::from(now.year()), month: i64::from(now.month()), day: i64::from(now.day()) }
    }

    pub fn stamp(self) -> ISODateString {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    pub fn weekday(self) -> i64 {
        (serial_of(self.year, self.month, self.day) + 4).rem_euclid(7)
    }

    pub fn add_days(self, days: i64) -> Self {
        Self::from_serial(serial_of(self.year, self.month, self.day) + days)
    }

    pub fn add_months(self, months: i64) -> Self {
        let first = Self::new(self.year, self.month + months, 1);
        let last = Self::new(first.year, first.month + 1, 0).day;
        CalendarDay { day: self.day.min(last), ..first }
    }

    pub fn same_month(self, other: Self) -> bool {
        self.year == other.year && self.month == other.month
    }

    fn first(self) -> Self {
        CalendarDay { day: 1, ..self }
    }

    fn noon(self) -> i64 {
        time::from_local(self.year, self.month, self.day, 12, 0, 0).unwrap_or(0)
    }
}

pub fn calendar_days(view: CalendarDay, week_start: i64) -> Vec<CalendarDay> {
    let first = view.first();
    let start = first.add_days(-((first.weekday() - week_start + 7) % 7));
    (0..42).map(|index| start.add_days(index)).collect()
}

pub fn calendar_step(key: &str, shift: bool, from: CalendarDay, week_start: i64) -> Option<CalendarDay> {
    let offset = (from.weekday() - week_start + 7) % 7;
    match key {
        "ArrowLeft" => Some(from.add_days(-1)),
        "ArrowRight" => Some(from.add_days(1)),
        "ArrowUp" => Some(from.add_days(-7)),
        "ArrowDown" => Some(from.add_days(7)),
        "Home" => Some(from.add_days(-offset)),
        "End" => Some(from.add_days(6 - offset)),
        "PageUp" => Some(from.add_months(if shift { -12 } else { -1 })),
        "PageDown" => Some(from.add_months(if shift { 12 } else { 1 })),
        _ => None,
    }
}

pub fn calendar_tabbable(view: CalendarDay, focused: Option<&str>, selected: Option<&str>, today: &str) -> ISODateString {
    [focused, selected, Some(today)]
        .into_iter()
        .flatten()
        .find(|date| CalendarDay::parse(date).same_month(view))
        .map_or_else(|| view.first().stamp(), str::to_owned)
}

fn month_title(view: CalendarDay) -> String {
    date_formatter(&DateOptions { month: Some(Style::Long), year: Some(Style::Numeric), ..DateOptions::default() }, view.noon())
}

fn full_date(day: CalendarDay) -> String {
    let options =
        DateOptions { weekday: Some(Style::Long), month: Some(Style::Long), day: Some(Style::Numeric), year: Some(Style::Numeric), ..DateOptions::default() };
    date_formatter(&options, day.noon())
}

#[component]
pub fn Calendar(
    #[props(!optional, default)] value: Option<Option<ISODateString>>,
    on_change: Option<EventHandler<ISODateString>>,
    #[props(default = WeekdayName::Sun)] week_starts_on: WeekdayName,
    #[props(default = true)] has_outside_days: bool,
    focus_date: Option<ISODateString>,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let week_start = week_starts_on as i64;
    let mut own = use_signal(|| None::<ISODateString>);
    let controlled = value.is_some();
    let selected = value.unwrap_or_else(|| own());
    let today = CalendarDay::today().stamp();
    let mut view = use_signal(|| CalendarDay::parse(focus_date.as_deref().or(selected.as_deref()).unwrap_or(&today)));
    let mut focused = use_signal(|| None::<ISODateString>);
    let grid = use_element();
    let mut moved = use_hook(|| CopyValue::new(false));

    use_layout(focus_date.clone(), move || {
        if let Some(date) = &focus_date {
            view.set(CalendarDay::parse(date));
        }
    });

    let shown = view();
    let days = calendar_days(shown, week_start);
    let tabbable = calendar_tabbable(shown, focused().as_deref(), selected.as_deref(), &today);

    use_after_every_render({
        let tabbable = tabbable.clone();
        move || {
            if !moved.replace(false) {
                return;
            }
            if let Some(button) = grid.get().and_then(|grid| grid.query_html(&format!("button[data-date=\"{tabbable}\"]"))) {
                let _ = button.focus();
            }
        }
    });

    let pick = move |date: CalendarDay| {
        if !date.same_month(view()) {
            view.set(date);
        }
        focused.set(Some(date.stamp()));
        if !controlled {
            own.set(Some(date.stamp()));
        }
        if let Some(on_change) = on_change {
            on_change.call(date.stamp());
        }
    };

    let from = CalendarDay::parse(&tabbable);
    let on_key_down = move |event: KeyboardEvent| {
        let held = event.modifiers();
        if held.alt() || held.ctrl() || held.meta() {
            return;
        }
        let Some(next) = calendar_step(&event.key().to_string(), held.shift(), from, week_start) else { return };
        event.prevent_default();
        if !next.same_month(view()) {
            view.set(next);
        }
        focused.set(Some(next.stamp()));
        moved.set(true);
    };

    let mut turn = move |months: i64| {
        let current = view();
        view.set(current.first().add_months(months));
        focused.set(None);
    };

    let title = month_title(shown);
    let order: Vec<i64> = (0..7).map(|index| (week_start + index) % 7).collect();

    rsx! {
        div { class: classes!("flex w-max flex-col gap-1", class), ..attributes,
            div { class: "flex items-center justify-between gap-2",
                span { class: "ps-2 text-body font-semibold text-ink tabular-nums", "aria-live": "polite", "{title}" }
                div { class: "flex items-center gap-0.5",
                    IconButton { size: ButtonSize::Sm, label: t!("Previous month"), icon: rsx! { ChevronLeft { size: 16 } }, on_click: move |_| turn(-1) }
                    IconButton { size: ButtonSize::Sm, label: t!("Next month"), icon: rsx! { ChevronRight { size: 16 } }, on_click: move |_| turn(1) }
                }
            }
            div { onmounted: grid.mount(), role: "grid", "aria-label": "{title}", onkeydown: on_key_down, class: "flex flex-col",
                div { role: "row", class: "grid grid-cols-7",
                    for day in order {
                        div {
                            key: "{day}",
                            role: "columnheader",
                            "aria-label": long_name(day),
                            class: "flex h-7 w-9 items-center justify-center text-meta text-ink-tertiary",
                            {short_name(day)}
                        }
                    }
                }
                for (week , dates) in days.chunks(7).enumerate() {
                    div { key: "{week}", role: "row", class: "grid grid-cols-7",
                        for date in dates.iter().copied() {
                            CalendarCell {
                                key: "{date.stamp()}",
                                date,
                                is_outside: !date.same_month(shown),
                                is_selected: selected.as_deref() == Some(date.stamp().as_str()),
                                is_today: date.stamp() == today,
                                is_tabbable: date.stamp() == tabbable,
                                is_hidden: !has_outside_days && !date.same_month(shown),
                                on_pick: pick,
                                on_focus: move |date: CalendarDay| focused.set(Some(date.stamp())),
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn CalendarCell(
    date: CalendarDay,
    is_outside: bool,
    is_selected: bool,
    is_today: bool,
    is_tabbable: bool,
    is_hidden: bool,
    on_pick: EventHandler<CalendarDay>,
    on_focus: EventHandler<CalendarDay>,
) -> Element {
    if is_hidden {
        return rsx! {
            div { role: "gridcell", class: "h-9 w-9" }
        };
    }
    rsx! {
        div { role: "gridcell", "aria-selected": is_selected.then_some("true"), class: "flex h-9 w-9 items-center justify-center",
            button {
                r#type: "button",
                "data-date": date.stamp(),
                tabindex: if is_tabbable { 0 } else { -1 },
                "aria-label": full_date(date),
                "aria-current": is_today.then_some("date"),
                onclick: move |_| on_pick.call(date),
                onfocus: move |_| on_focus.call(date),
                class: classes!(
                    "flex size-8 items-center justify-center rounded-full text-body tabular-nums",
                    if is_outside { "text-ink-tertiary" } else { "text-ink" },
                    is_today.then_some("font-semibold inset-ring-1 inset-ring-hairline"),
                    if is_selected { "bg-ink text-app" } else { "hover:bg-hover" },
                ),
                "{date.day}"
            }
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
    fn 여섯_주를_골든과_같은_날로_채운다() {
        for case in golden("days") {
            let view = CalendarDay::parse(case["date"].as_str().unwrap());
            let days = calendar_days(view, case["weekStart"].as_i64().unwrap());
            assert_eq!(serde_json::json!(days.iter().map(|day| day.stamp()).collect::<Vec<_>>()), case["days"], "{} {}", case["date"], case["weekStart"]);
        }
    }

    #[test]
    fn 키로_옮긴_날이_골든과_같다() {
        for case in golden("steps") {
            let from = CalendarDay::parse(case["date"].as_str().unwrap());
            let next = calendar_step(case["key"].as_str().unwrap(), case["shift"].as_bool().unwrap(), from, case["weekStart"].as_i64().unwrap());
            assert_eq!(next.map(CalendarDay::stamp).as_deref(), case["next"].as_str(), "{} {} {}", case["date"], case["key"], case["shift"]);
        }
        assert_eq!(calendar_step("Enter", false, CalendarDay::new(2024, 1, 1), 0), None);
    }

    #[test]
    fn 날_번호는_1970년_첫날부터_센다() {
        assert_eq!(serial_of(1970, 1, 1), 0);
        assert_eq!(serial_of(2000, 3, 1), 11_017);
        for serial in (-800_000..800_000).step_by(97) {
            let day = CalendarDay::from_serial(serial);
            assert_eq!(serial_of(day.year, day.month, day.day), serial);
        }
    }

    #[test]
    fn 탭으로_닿는_날은_보이는_달에서_고른다() {
        let view = CalendarDay::new(2024, 2, 1);
        assert_eq!(calendar_tabbable(view, Some("2024-02-03"), Some("2024-02-09"), "2024-02-20"), "2024-02-03");
        assert_eq!(calendar_tabbable(view, Some("2024-03-03"), Some("2024-02-09"), "2024-02-20"), "2024-02-09");
        assert_eq!(calendar_tabbable(view, None, Some("2024-01-09"), "2024-02-20"), "2024-02-20");
        assert_eq!(calendar_tabbable(view, None, None, "2023-02-20"), "2024-02-01");
    }
}
