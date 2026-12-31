use jskit::time;
use shared_base::local_day_stamp;
use shared_protocol::protocol::{
    CalendarDayValue, CalendarOccurrenceValue, CalendarState, CalendarValue, CalendarWeekArgs, CalendarWeekValue, LoadArgs, OVERVIEW_INTENTS, OVERVIEW_TOPICS,
};
use ui_base::icons::{AlignLeft, CalendarSearch, ChevronLeft, ChevronRight, Clock, Link as LinkIcon, Lock, MapPin, RefreshCw, Repeat, Video};
use ui_base::prelude::*;
use ui_kit::ui::{
    Alignment, Button as GroupButton, ButtonGroup, ButtonSize, ButtonVariant as GroupVariant, Calendar, Heading, IconButton as GroupIconButton, Link,
    Placement, Popover, Text, TextColor, TextType, WeekdayName, use_fresh, use_node_ref,
};
use ui_kit::{Button, ButtonVariant, CopyButton, Empty, IconButton, InlineError, ListColumn, PageHeader, Rise, Size, Spinner};
use web_sys::HtmlElement;

use crate::fixture_route::calendar_fixture_requested;

const DETAIL_WIDTH: i32 = 440;

#[component]
pub fn CalendarView(active: bool) -> Element {
    let core = use_core();
    let status = use_connection_status()();
    let calendar = use_topic::<CalendarValue>(OVERVIEW_TOPICS.calendar)();
    let reload = use_keyed_intent(OVERVIEW_INTENTS.calendar_load, "overview.calendar.load");
    use_mount(move || {
        if calendar_fixture_requested()
            && let Some(client) = core.daemon_client()
        {
            crate::dev_fixture::install(&client);
        }
    });
    let mut anchor = use_signal(|| time::iso(time::now_ms()));
    let mut direction = use_signal(|| 0i32);
    let mut opened = use_signal(|| None::<CalendarOccurrenceValue>);
    let opened_card = use_node_ref();

    use_layout((active, status), move || {
        if active && status == ConnectionStatus::Open {
            core.intent(OVERVIEW_INTENTS.calendar_load, LoadArgs::default(), None);
        }
    });
    use_layout(active, move || {
        if !active && opened.peek().is_some() {
            opened.set(None);
        }
    });

    let query = use_query_with::<CalendarWeekValue>(
        OVERVIEW_INTENTS.calendar_week,
        Some(CalendarWeekArgs { anchor: anchor() }),
        (calendar.as_ref().map(|calendar| calendar.revision), active),
    );
    let mut kept = use_hook(|| CopyValue::new(None::<CalendarWeekValue>));
    if let Some(data) = query.data() {
        kept.set(Some(data));
    }
    let week = kept.cloned();

    let state = calendar.as_ref().map(|calendar| calendar.state);
    let go = use_callback(move |(to, by): (String, i32)| {
        opened.set(None);
        direction.set(by);
        anchor.set(to);
    });
    let pending = state == Some(CalendarState::Loading) || reload.pending;
    let refresh = use_callback(move |()| drop(reload.run::<Value>(LoadArgs { force: Some(true) })));
    let (previous, next) = week.as_ref().map(|week| (week.previous_anchor.clone(), week.next_anchor.clone())).unwrap_or_default();
    let step = move |to: String, by: i32| {
        if !to.is_empty() {
            go.call((to, by));
        }
    };
    let subtitle = week.as_ref().map(|week| rsx! { span { class: "cal-range", "{week.range_label}" } });
    let failure = calendar.filter(|calendar| calendar.state == CalendarState::Failed).map(|calendar| calendar.message.unwrap_or_default());

    rsx! {
        ListColumn { class: "cal",
            PageHeader { title: rsx! { {t!("Calendar")} }, divider: false, subtitle,
                ButtonGroup { label: t!("Move by week"), size: ButtonSize::Sm,
                    GroupIconButton {
                        label: t!("Previous week"),
                        tooltip: t!("Previous week"),
                        variant: GroupVariant::Secondary,
                        size: ButtonSize::Sm,
                        icon: rsx! { ChevronLeft { size: 16 } },
                        is_disabled: week.is_none(),
                        on_click: move |_| step(previous.clone(), -1),
                    }
                    GroupButton {
                        label: t!("Today"),
                        variant: GroupVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_click: move |_| step(time::iso(time::now_ms()), 0),
                    }
                    GroupIconButton {
                        label: t!("Next week"),
                        tooltip: t!("Next week"),
                        variant: GroupVariant::Secondary,
                        size: ButtonSize::Sm,
                        icon: rsx! { ChevronRight { size: 16 } },
                        is_disabled: week.is_none(),
                        on_click: move |_| step(next.clone(), 1),
                    }
                }
                DateJump {
                    first: week.as_ref().and_then(|week| week.days.first()).map(|day| day.date.clone()),
                    last: week.as_ref().and_then(|week| week.days.last()).map(|day| day.date.clone()),
                    disabled: week.is_none(),
                    on_pick: go,
                }
                Button { size: Size::Sm, variant: ButtonVariant::Ghost, pending, on_click: move |_| refresh.call(()),
                    RefreshCw { size: 16 }
                    {t!("Refresh events")}
                }
            }
            if let Some(message) = failure {
                div { class: "cal-notice", InlineError { message, on_retry: refresh } }
            }
            if let Some(week) = week.filter(|week| week.has_schedule) {
                WeekGrid {
                    week,
                    direction: direction(),
                    opened_key: opened.read().as_ref().map(|occurrence| occurrence.key.clone()),
                    on_open: move |(occurrence, card)| {
                        opened_card.set(Some(card));
                        opened.set(Some(occurrence));
                    },
                }
            } else if state == Some(CalendarState::Unconfigured) {
                Empty { title: t!("No calendar connected."), hint: t!("Enter your calendar's ICS address in Settings."),
                    Button { on_click: move |_| navigate("settings", Some(nav_focus([("pageID", "calendar")])), NavOptions::default()), {t!("Open settings")} }
                }
            } else {
                div { class: "cal-empty",
                    if state != Some(CalendarState::Failed) {
                        Spinner { size: 18 }
                    }
                }
            }
            for occurrence in opened() {
                Popover {
                    key: "{occurrence.key}",
                    anchor_ref: opened_card,
                    is_open: true,
                    on_open_change: move |open: bool| {
                        if !open {
                            opened.set(None);
                        }
                    },
                    placement: Placement::End,
                    alignment: Alignment::Start,
                    width: DETAIL_WIDTH,
                    padding: 5,
                    label: occurrence.title.clone(),
                    content: rsx! { EventDetail { occurrence } },
                }
            }
        }
    }
}

#[component]
fn WeekGrid(week: CalendarWeekValue, direction: i32, opened_key: Option<String>, on_open: EventHandler<(CalendarOccurrenceValue, HtmlElement)>) -> Element {
    let week_key = week.days.first().map_or_else(|| "week".to_owned(), |day| day.date.clone());
    let enter = use_week_entry(&week_key, direction);
    let keys: Vec<String> = week.days.iter().flat_map(|day| &day.occurrences).map(|occurrence| occurrence.key.clone()).collect();
    let fresh = use_fresh(&keys, &week_key);
    rsx! {
        div { class: "cal-grid",
            div { class: "cal-schedule",
                for week_key in [week_key] {
                    div { key: "{week_key}", class: "cal-week", "data-enter": enter.map(WeekEntry::as_str),
                        div { class: "cal-head",
                            for day in week.days.clone() {
                                DayHeader { key: "{day.date}", day }
                            }
                        }
                        div { class: "cal-rule" }
                        div { class: "cal-columns scroll",
                            for day in week.days.clone() {
                                Rise { key: "{day.date}", class: "cal-column", "data-today": "{day.is_today}",
                                    for (key, occurrence) in with_keys(day.occurrences, |occurrence| occurrence.key.clone()) {
                                        EventCard {
                                            key: "{key}",
                                            fresh: fresh.contains(&occurrence.key),
                                            expanded: opened_key.as_ref() == Some(&occurrence.key),
                                            occurrence,
                                            on_open,
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn EventCard(occurrence: CalendarOccurrenceValue, fresh: bool, expanded: bool, on_open: EventHandler<(CalendarOccurrenceValue, HtmlElement)>) -> Element {
    let card = use_element();
    let picked = occurrence.clone();
    rsx! {
        button {
            onmounted: card.mount(),
            r#type: "button",
            class: classes!("cal-card ui-lift", fresh.then_some("ui-flash")),
            "data-tentative": "{occurrence.is_tentative}",
            "data-private": "{occurrence.is_private}",
            "aria-haspopup": "dialog",
            "aria-expanded": "{expanded}",
            onclick: move |_| {
                if let Some(card) = card.get() {
                    on_open.call((picked.clone(), card));
                }
            },
            span { class: "cal-card-time",
                "{occurrence.time_label}"
                if occurrence.is_private {
                    Lock { size: 12 }
                } else if occurrence.is_recurring {
                    Repeat { size: 12 }
                }
            }
            span { class: "cal-card-title", "{occurrence.title}" }
        }
    }
}

jskit::string_enum! {
    enum WeekEntry { Next = "next", Previous = "previous", Jump = "jump" }
}

fn use_week_entry(key: &str, direction: i32) -> Option<WeekEntry> {
    let first = use_hook(|| key.to_owned());
    let mut moved = use_hook(|| CopyValue::new(false));
    if first != key {
        moved.set(true);
    }
    moved.cloned().then_some(match direction {
        1.. => WeekEntry::Next,
        0 => WeekEntry::Jump,
        _ => WeekEntry::Previous,
    })
}

fn local_date(iso: &str) -> Option<String> {
    time::parse(iso).map(local_day_stamp)
}

fn jump_of(date: &str, first: Option<&str>, last: Option<&str>) -> Option<(String, i32)> {
    let noon = time::parse(&format!("{date}T12:00:00"))?;
    let by = if first.is_some_and(|first| date < first) {
        -1
    } else if last.is_some_and(|last| date > last) {
        1
    } else {
        0
    };
    Some((time::iso(noon), by))
}

#[component]
fn DateJump(first: Option<String>, last: Option<String>, disabled: bool, on_pick: EventHandler<(String, i32)>) -> Element {
    let trigger = use_element();
    let mut open = use_signal(|| false);
    let first = first.as_deref().and_then(local_date);
    let last = last.as_deref().and_then(local_date);
    let focus_date = first.clone();
    let pick = use_callback(move |date: String| {
        open.set(false);
        if let Some(jump) = jump_of(&date, first.as_deref(), last.as_deref()) {
            on_pick.call(jump);
        }
    });
    rsx! {
        IconButton {
            reference: trigger,
            label: t!("Go to date"),
            disabled,
            "aria-haspopup": "dialog",
            "aria-expanded": "{open}",
            on_click: move |_| open.toggle(),
            CalendarSearch { size: 16 }
        }
        if open() {
            Popover {
                anchor_ref: trigger,
                is_open: true,
                on_open_change: move |next| open.set(next),
                placement: Placement::Below,
                alignment: Alignment::End,
                padding: 3,
                label: t!("Go to date"),
                content: rsx! {
                    Calendar { value: Some(None), week_starts_on: WeekdayName::Sun, has_outside_days: true, focus_date, on_change: pick }
                },
            }
        }
    }
}

#[component]
fn DayHeader(day: CalendarDayValue) -> Element {
    rsx! {
        div { class: "cal-day-head", "data-tone": day.tone.as_str(), "data-today": "{day.is_today}",
            span { class: if day.is_today { "cal-today" } else { "cal-day-number" }, "{day.day_number}" }
            span { "{day.weekday_symbol}" }
            span { class: "spacer" }
            if let Some(name) = day.holiday_name.filter(|name| !name.is_empty()) {
                span { class: "truncate cal-holiday", "{name}" }
            }
        }
    }
}

#[component]
fn EventDetail(occurrence: CalendarOccurrenceValue) -> Element {
    rsx! {
        div { class: "cal-detail",
            Heading { level: 3, class: "cal-detail-title selectable", "{occurrence.title}" }
            if occurrence.is_private {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, class: "cal-detail-flag",
                    Lock { size: 12 }
                    {t!("This is a private event.")}
                }
            }
            if occurrence.is_tentative {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, {t!("Tentative")} }
            }
            DetailRow { icon: rsx! { Clock { size: 16 } }, "{occurrence.detail_time_label}" }
            if let Some(summary) = occurrence.recurrence_summary.filter(|summary| !summary.is_empty()) {
                DetailRow { icon: rsx! { Repeat { size: 16 } }, "{summary}" }
            }
            if let Some(url) = occurrence.meeting_url.filter(|url| !url.is_empty()) {
                DetailRow { icon: rsx! { Video { size: 16 } }, MeetingLink { url } }
            }
            if !occurrence.location.is_empty() {
                DetailRow { icon: rsx! { MapPin { size: 16 } }, span { class: "selectable", "{occurrence.location}" } }
            }
            if !occurrence.notes.is_empty() {
                DetailRow { icon: rsx! { AlignLeft { size: 16 } },
                    div { class: "cal-notes selectable",
                        for (index , run) in occurrence.notes.into_iter().enumerate() {
                            if let Some(link) = run.link.filter(|link| !link.is_empty()) {
                                Link {
                                    key: "{index}",
                                    href: link.clone(),
                                    on_click: move |event: MouseEvent| {
                                        event.prevent_default();
                                        open_external(&link);
                                    },
                                    "{run.text}"
                                }
                            } else {
                                span { key: "{index}", "{run.text}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn MeetingLink(url: String) -> Element {
    let joined = url.clone();
    rsx! {
        div { class: "cal-detail-meeting",
            div {
                Button { size: Size::Sm, variant: ButtonVariant::Primary, on_click: move |_| open_external(&joined), {t!("Join video call")} }
            }
            div { class: "cal-detail-url",
                LinkIcon { size: 12, class: "cal-faint" }
                span { class: "truncate selectable", "{url}" }
                CopyButton { text: url }
            }
        }
    }
}

#[component]
fn DetailRow(icon: Element, children: Element) -> Element {
    rsx! {
        div { class: "cal-detail-row",
            span { class: "cal-detail-icon", {icon} }
            div { class: "cal-detail-body", {children} }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 고른_날짜가_주의_앞뒤인지에_따라_넘기는_방향이_정해진다() {
        let (first, last) = (Some("2026-10-18"), Some("2026-10-24"));
        let by = |date: &str| jump_of(date, first, last).map(|(_, by)| by);
        assert_eq!(by("2026-10-17"), Some(-1));
        assert_eq!(by("2026-10-18"), Some(0));
        assert_eq!(by("2026-10-24"), Some(0));
        assert_eq!(by("2026-10-25"), Some(1));
        assert_eq!(jump_of("2026-10-25", None, None).map(|(_, by)| by), Some(0));
    }

    #[test]
    fn 고른_날짜는_그날_정오를_가리킨다() {
        let (anchor, _) = jump_of("2026-10-21", None, None).unwrap();
        assert_eq!(time::parse(&anchor), time::from_local(2026, 10, 21, 12, 0, 0));
        assert_eq!(local_date(&anchor).as_deref(), Some("2026-10-21"));
    }
}
