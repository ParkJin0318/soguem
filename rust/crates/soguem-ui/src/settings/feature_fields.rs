use shared_protocol::{SESSION_TEXT_SIZE, SessionNotificationKind, SessionNotificationLevel, SettingsFormOption, summary_model_ref};
use shared_session::{WORKER_LIMIT, model_key};
use ui_base::prelude::*;
use ui_kit::ui::{Text, TextColor, TextType};
use ui_kit::{SelectOption, Slider, TabOption, Tabs, TabsVariant, TextField, Toggle};
use view_genui::GenuiSettingsForm;
use view_meetings::{MeetingFormPatch, MeetingFormValue, MeetingSettingsForm};
use view_remote::{RemoteFormPatch, RemoteFormValue, RemoteSettingsForm};

use super::group::{ControlWidth, SettingRow, SettingsGroup};
use super::packs::PackList;
use super::page::{PageContext, SettingsPatch, enabled};

pub fn feature_field(module: &str, page: &PageContext) -> Option<Element> {
    match module {
        "sessions" => Some(sessions(page)),
        "meetings" => Some(meetings(page)),
        "genui" => Some(rsx! { GenuiSettingsForm {} }),
        "remote" => Some(remote(page)),
        "calendar" => Some(calendar(page)),
        _ => None,
    }
}

pub fn lasting_field(module: &str, page: &PageContext) -> Option<Element> {
    let change = page.change;
    (module == "plugins").then(|| {
        rsx! {
            PackList {
                settings: page.settings.clone(),
                on_change: move |packs_off| change.call(SettingsPatch { packs_off: Some(packs_off), ..SettingsPatch::default() }),
            }
        }
    })
}

fn level_options(options: &[SettingsFormOption]) -> Vec<TabOption<SessionNotificationLevel>> {
    options.iter().filter_map(|option| Some(TabOption::new(SessionNotificationLevel::parse(&option.value)?, option.label.clone()))).collect()
}

fn sessions(page: &PageContext) -> Element {
    let PageContext { settings, change, form, .. } = page;
    let change = *change;
    let notifications = settings.session_notifications;
    let kinds = form.as_ref().map(|form| form.session_notification_kinds.clone()).unwrap_or_default();
    let kinds: Vec<_> = kinds.into_iter().filter_map(|kind| Some((SessionNotificationKind::parse(&kind.value)?, kind))).collect();
    let levels = form.as_ref().map(|form| level_options(&form.session_notification_levels)).unwrap_or_default();
    rsx! {
        SettingsGroup { title: t!("Appearance"),
            SettingRow {
                title: t!("Text size"),
                description: t!(
                    "Set by the conversation text. The text and line spacing of the input box, tool lines and side panels change with it. The default is {default}px.",
                    default = SESSION_TEXT_SIZE.default
                ),
                width: ControlWidth::Field,
                control: rsx! {
                    Slider {
                        label: t!("Session text size"),
                        min: SESSION_TEXT_SIZE.min as f64,
                        max: SESSION_TEXT_SIZE.max as f64,
                        step: 1.0,
                        value: settings.session_text_size as f64,
                        on_change: move |size: f64| change.call(SettingsPatch { session_text_size: Some(size as i64), ..SettingsPatch::default() }),
                    }
                    Text { r#type: TextType::Body, color: TextColor::Secondary, has_tabular_numbers: true, class: "settings-value", "{settings.session_text_size}" "px" }
                },
            }
        }
        SettingsGroup { title: t!("Behavior"),
            SettingRow {
                title: t!("Prepare the next new session"),
                description: t!("The next new session in the folder you opened last starts without waiting. Uses the memory of one agent process."),
                control: rsx! {
                    Toggle {
                        label: t!("Prepare the next new session"),
                        checked: settings.session_prewarm,
                        on_change: move |on| change.call(SettingsPatch { session_prewarm: Some(on), ..SettingsPatch::default() }),
                    }
                },
            }
            SettingRow {
                title: t!("Worker limit"),
                description: t!(
                    "The most worker sessions one session can run at once by delegating to other agents. Each worker starts its own agent process. The default is {default}.",
                    default = WORKER_LIMIT.default
                ),
                width: ControlWidth::Field,
                control: rsx! {
                    Slider {
                        label: t!("Worker limit"),
                        min: WORKER_LIMIT.min as f64,
                        max: WORKER_LIMIT.max as f64,
                        step: 1.0,
                        value: settings.session_worker_limit as f64,
                        on_change: move |limit: f64| change.call(SettingsPatch { session_worker_limit: Some(limit as i64), ..SettingsPatch::default() }),
                    }
                    Text { r#type: TextType::Body, color: TextColor::Secondary, has_tabular_numbers: true, class: "settings-value",
                        {t!("{sessionWorkerLimit, plural, one {# worker} other {# workers}}", sessionWorkerLimit = settings.session_worker_limit)}
                    }
                },
            }
        }
        SettingsGroup {
            title: t!("Notifications"),
            description: t!("The session you're viewing doesn't notify. A badge only puts a count on the Dock icon; a banner also shows a system notification."),
            for (kind, option) in kinds {
                SettingRow {
                    key: "{option.value}",
                    title: option.label.clone(),
                    description: option.help,
                    control: rsx! {
                        Tabs {
                            variant: TabsVariant::Segmented,
                            id: t!("{label} notifications", label = option.label),
                            options: levels.clone(),
                            value: notifications.get(kind),
                            on_change: move |level| change.call(SettingsPatch {
                                session_notifications: Some(notifications.with(kind, level)),
                                ..SettingsPatch::default()
                            }),
                        }
                    },
                }
            }
        }
    }
}

fn select_options(options: &[SettingsFormOption]) -> Vec<SelectOption<String>> {
    options.iter().map(|option| SelectOption::new(option.value.clone(), option.label.clone())).collect()
}

fn meetings(page: &PageContext) -> Element {
    let PageContext { settings, change, form, .. } = page;
    let change = *change;
    let form = form.clone().unwrap_or_default();
    let value = MeetingFormValue {
        summary_model: settings.summary_model.clone(),
        boost_input_volume: settings.boost_input_volume,
        transcription_language: settings.transcription_language.clone(),
        transcription_glossary: settings.transcription_glossary.clone(),
        scheduled_prompt_enabled: settings.scheduled_prompt_enabled,
        scheduled_prompt_lead_minutes: settings.scheduled_prompt_lead_minutes,
        scheduled_prompt_trail_minutes: settings.scheduled_prompt_trail_minutes,
    };
    rsx! {
        MeetingSettingsForm {
            value,
            language_options: select_options(&form.language_options),
            calendar: enabled(settings, &["calendar"]),
            model_options: select_options(&form.model_options),
            summary_model: model_key(&summary_model_ref(settings)),
            lead_options: select_options(&form.scheduled_prompt_lead_options),
            trail_options: select_options(&form.scheduled_prompt_trail_options),
            on_change: move |patch: MeetingFormPatch| {
                change.call(SettingsPatch {
                    summary_model: patch.summary_model,
                    boost_input_volume: patch.boost_input_volume,
                    transcription_language: patch.transcription_language,
                    transcription_glossary: patch.transcription_glossary,
                    scheduled_prompt_enabled: patch.scheduled_prompt_enabled,
                    scheduled_prompt_lead_minutes: patch.scheduled_prompt_lead_minutes,
                    scheduled_prompt_trail_minutes: patch.scheduled_prompt_trail_minutes,
                    ..SettingsPatch::default()
                });
            },
        }
    }
}

fn remote(page: &PageContext) -> Element {
    let PageContext { settings, change, .. } = page;
    let change = *change;
    let value = RemoteFormValue { remote_allowed_logins: settings.remote_allowed_logins.clone(), remote_allow_localhost: settings.remote_allow_localhost };
    rsx! {
        RemoteSettingsForm {
            value,
            on_change: move |RemoteFormPatch { remote_allowed_logins, remote_allow_localhost }| {
                change.call(SettingsPatch { remote_allowed_logins, remote_allow_localhost, ..SettingsPatch::default() });
            },
        }
    }
}

fn calendar(page: &PageContext) -> Element {
    let PageContext { settings, change, .. } = page;
    let change = *change;
    rsx! {
        SettingsGroup { title: t!("Feeds"),
            SettingRow {
                title: t!("Calendar ICS address"),
                description: t!("The calendar tab reads this feed."),
                help: t!("The external sharing (ICS) address from NAVER WORKS calendar settings. The address contains a public key, so don't paste it anywhere else."),
                detail: rsx! {
                    TextField {
                        r#type: "password",
                        auto_complete: "off",
                        placeholder: "https://…/calendar.ics",
                        value: settings.calendar_ics_url.clone(),
                        on_change: move |url| change.call(SettingsPatch { calendar_ics_url: Some(url), ..SettingsPatch::default() }),
                    }
                },
            }
            SettingRow {
                title: t!("Holiday ICS address"),
                description: t!("Leave empty to hide holidays."),
                help: t!("The default is Google's Holidays in South Korea calendar. Observances don't count as holidays."),
                detail: rsx! {
                    TextField {
                        r#type: "password",
                        auto_complete: "off",
                        placeholder: "https://…/holidays.ics",
                        value: settings.holiday_ics_url.clone(),
                        on_change: move |url| change.call(SettingsPatch { holiday_ics_url: Some(url), ..SettingsPatch::default() }),
                    }
                },
            }
        }
    }
}
