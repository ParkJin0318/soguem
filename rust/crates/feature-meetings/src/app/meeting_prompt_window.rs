use shared_base::t;
use shared_content::{CalendarOccurrence, CalendarSchedule, occurrences};
use shared_protocol::{DEFAULT_SCHEDULED_PROMPT, IntegrationSettings, SCHEDULED_PROMPT_MAX_MINUTES, SettingsFormOption};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PromptWindow {
    pub lead: i64,
    pub trail: i64,
}

const DEFAULT_PROMPT_WINDOW: PromptWindow =
    PromptWindow { lead: DEFAULT_SCHEDULED_PROMPT.lead_minutes * 60, trail: DEFAULT_SCHEDULED_PROMPT.trail_minutes * 60 };

const HORIZON: i64 = 86_400;

const LEAD_MINUTES: [i64; 7] = [0, 1, 2, 3, 5, 10, 15];
const TRAIL_MINUTES: [i64; 7] = [1, 3, 5, 10, 15, 30, 60];

pub fn scheduled_prompt_lead_options() -> Vec<SettingsFormOption> {
    let label = |minutes| match minutes {
        0 => t!("At start"),
        _ => t!("{minutes, plural, one {# minute} other {# minutes}} before start", minutes = minutes),
    };
    LEAD_MINUTES.iter().map(|minutes| SettingsFormOption { value: minutes.to_string(), label: label(*minutes) }).collect()
}

pub fn scheduled_prompt_trail_options() -> Vec<SettingsFormOption> {
    let label = |minutes: i64| t!("{minutes, plural, one {# minute} other {# minutes}} after start", minutes = minutes);
    TRAIL_MINUTES.iter().map(|minutes| SettingsFormOption { value: minutes.to_string(), label: label(*minutes) }).collect()
}

pub fn scheduled_prompt_window(settings: &IntegrationSettings) -> Option<PromptWindow> {
    if !settings.scheduled_prompt_enabled {
        return None;
    }
    let clamp = |minutes: i64, floor: i64| minutes.max(floor).min(SCHEDULED_PROMPT_MAX_MINUTES);
    Some(PromptWindow { lead: clamp(settings.scheduled_prompt_lead_minutes, 0) * 60, trail: clamp(settings.scheduled_prompt_trail_minutes, 1) * 60 })
}

pub fn due(schedule: &CalendarSchedule, now: i64, window: Option<PromptWindow>) -> Option<CalendarOccurrence> {
    let window = window.unwrap_or(DEFAULT_PROMPT_WINDOW);
    candidates(schedule, now, window).find(|item| opens(item, window) <= now && now < closes(item, window))
}

pub fn next_boundary(schedule: &CalendarSchedule, now: i64, window: Option<PromptWindow>) -> Option<i64> {
    let window = window.unwrap_or(DEFAULT_PROMPT_WINDOW);
    candidates(schedule, now, window).flat_map(|item| [opens(&item, window), closes(&item, window)]).filter(|boundary| *boundary > now).min()
}

fn candidates(schedule: &CalendarSchedule, now: i64, window: PromptWindow) -> impl Iterator<Item = CalendarOccurrence> {
    occurrences(schedule, now - window.trail * 1000, now + HORIZON * 1000).into_iter().filter(|item| !item.is_all_day && !item.is_private)
}

fn opens(occurrence: &CalendarOccurrence, window: PromptWindow) -> i64 {
    occurrence.start - window.lead * 1000
}

fn closes(occurrence: &CalendarOccurrence, window: PromptWindow) -> i64 {
    occurrence.start + window.trail * 1000
}
