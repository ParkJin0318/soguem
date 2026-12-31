use serde::Serialize;
use shared_base::{MessagePart, t_parts};
use ui_base::prelude::*;
use ui_kit::{Card, FormRow, Select, SelectOption, TabOption, Tabs, TextField, ToggleRow};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeetingFormValue {
    pub summary_model: String,
    pub boost_input_volume: bool,
    pub transcription_language: String,
    pub transcription_glossary: String,
    pub scheduled_prompt_enabled: bool,
    pub scheduled_prompt_lead_minutes: i64,
    pub scheduled_prompt_trail_minutes: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingFormPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boost_input_volume: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcription_language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcription_glossary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheduled_prompt_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheduled_prompt_lead_minutes: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheduled_prompt_trail_minutes: Option<i64>,
}

#[derive(Clone, PartialEq)]
enum Window {
    From,
    Until,
    Text(String),
}

fn window_parts() -> Vec<Window> {
    let parts = t_parts("{from} to {until}", &[("from", Window::From), ("until", Window::Until)]);
    parts
        .into_iter()
        .filter_map(|part| match part {
            MessagePart::Slot(slot) => Some(slot),
            MessagePart::Text(text) => {
                let text = jskit::text::trim(&text);
                (!text.is_empty()).then(|| Window::Text(text.to_owned()))
            }
        })
        .collect()
}

#[component]
pub fn MeetingSettingsForm(
    value: MeetingFormValue,
    language_options: Vec<SelectOption<String>>,
    model_options: Vec<SelectOption<String>>,
    #[props(into)] summary_model: String,
    calendar: bool,
    lead_options: Vec<SelectOption<String>>,
    trail_options: Vec<SelectOption<String>>,
    on_change: EventHandler<MeetingFormPatch>,
) -> Element {
    let change = move |patch: MeetingFormPatch| on_change.call(patch);
    let languages: Vec<TabOption<String>> = language_options.into_iter().map(|option| TabOption::new(option.value, option.label)).collect();
    rsx! {
        Card { title: t!("Recording"),
            ToggleRow {
                label: t!("Boost input volume"),
                hint: t!("On a call, you also sound louder to the other side."),
                help: t!("Raises the system microphone input to maximum only while recording, and restores the original level when you stop. On a call, you also sound louder to the other side."),
                checked: value.boost_input_volume,
                on_change: move |on| change(MeetingFormPatch { boost_input_volume: Some(on), ..Default::default() }),
            }
        }
        Card { title: t!("Transcription"),
            FormRow { label: t!("Language"), help: t!("The transcription decoder and the summary prompt use the same language."),
                Tabs {
                    id: "settings-language",
                    options: languages,
                    value: value.transcription_language,
                    on_change: move |language| change(MeetingFormPatch { transcription_language: Some(language), ..Default::default() }),
                }
            }
            FormRow {
                label: t!("Glossary"),
                hint: t!("Separate with commas. Meeting titles and attendees are added automatically."),
                help: t!("List product names and team terms, separated by commas. They are read before transcription starts, so similar-sounding speech is written as these words."),
                TextField {
                    placeholder: t!("Product names, team terms, …"),
                    value: value.transcription_glossary,
                    on_change: move |glossary| change(MeetingFormPatch { transcription_glossary: Some(glossary), ..Default::default() }),
                }
            }
            div { class: "form-note", {t!("Transcription runs on this device after recording ends. Audio never leaves it.")} }
        }
        Card { title: t!("Summary"),
            FormRow {
                label: t!("Model"),
                hint: t!("This model summarizes the meeting once transcription finishes."),
                help: t!("The model you choose decides which agent runs the summary. Only models of installed, signed-in agents are shown. Applies from the next summary after you save."),
                Select {
                    value: summary_model,
                    options: model_options,
                    on_change: move |model| change(MeetingFormPatch { summary_model: Some(model), ..Default::default() }),
                }
            }
        }
        Card { title: t!("Event widget"),
            if calendar {
                ToggleRow {
                    label: t!("Show the recording widget around event start times"),
                    hint: t!("Not shown for all-day or private events."),
                    help: t!("Finds meetings about to start in the calendar tab's feeds and shows the recording widget. If you record from the widget, the event title becomes the recording title. The call detection widget still appears when this is off."),
                    checked: value.scheduled_prompt_enabled,
                    on_change: move |on| change(MeetingFormPatch { scheduled_prompt_enabled: Some(on), ..Default::default() }),
                }
                if value.scheduled_prompt_enabled {
                    FormRow {
                        label: t!("When to show"),
                        hint: t!("The widget stays up only during this window."),
                        help: t!("Once you start recording from the widget or close it, it won't show again for that meeting."),
                        for (part_key, part) in window_parts().into_iter().enumerate() {
                            match part {
                                Window::From => rsx! {
                                    Select {
                                        key: "{part_key}",
                                        value: value.scheduled_prompt_lead_minutes.to_string(),
                                        options: lead_options.clone(),
                                        on_change: move |lead: String| change(MeetingFormPatch { scheduled_prompt_lead_minutes: lead.parse().ok(), ..Default::default() }),
                                    }
                                },
                                Window::Until => rsx! {
                                    Select {
                                        key: "{part_key}",
                                        value: value.scheduled_prompt_trail_minutes.to_string(),
                                        options: trail_options.clone(),
                                        on_change: move |trail: String| change(MeetingFormPatch { scheduled_prompt_trail_minutes: trail.parse().ok(), ..Default::default() }),
                                    }
                                },
                                Window::Text(text) => rsx! {
                                    span { key: "{part_key}", class: "caption", style: "flex:none", "{text}" }
                                },
                            }
                        }
                    }
                }
            } else {
                div { class: "form-note", {t!("Turn on the calendar feature to show the recording widget around event start times.")} }
            }
        }
    }
}
