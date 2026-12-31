use serde_json::{Value, json};
use shared_base::{Locale, default_sidebar};
use shared_protocol::{DEFAULT_SCHEDULED_PROMPT, IntegrationSettings, SESSION_TEXT_SIZE, integration_settings_schema};

fn parse(saved: Value) -> IntegrationSettings {
    integration_settings_schema().decode(&saved).unwrap()
}

#[test]
fn 일정_위젯_설정_키가_없는_옛_행은_켜진_채_기본_창_1분_전부터_3분_뒤까지_으로_읽는다() {
    let settings = parse(json!({ "transcriptionLanguage": "en" }));
    assert!(settings.scheduled_prompt_enabled);
    assert_eq!(settings.scheduled_prompt_lead_minutes, DEFAULT_SCHEDULED_PROMPT.lead_minutes);
    assert_eq!(settings.scheduled_prompt_trail_minutes, DEFAULT_SCHEDULED_PROMPT.trail_minutes);
    assert_eq!(settings.transcription_language, "en");
}

#[test]
fn 일정_위젯_설정_저장된_값을_그대로_읽는다() {
    let settings = parse(json!({ "scheduledPromptEnabled": false, "scheduledPromptLeadMinutes": 0, "scheduledPromptTrailMinutes": 15 }));
    assert!(!settings.scheduled_prompt_enabled);
    assert_eq!(settings.scheduled_prompt_lead_minutes, 0);
    assert_eq!(settings.scheduled_prompt_trail_minutes, 15);
}

#[test]
fn 일정_위젯_설정_범위_밖이거나_모양이_어긋난_값은_행을_버리지_않고_기본값으로_떨어뜨린다() {
    let settings = parse(json!({ "transcriptionLanguage": "ja", "scheduledPromptLeadMinutes": -1, "scheduledPromptTrailMinutes": "5" }));
    assert_eq!(settings.transcription_language, "ja");
    assert_eq!(settings.scheduled_prompt_lead_minutes, DEFAULT_SCHEDULED_PROMPT.lead_minutes);
    assert_eq!(settings.scheduled_prompt_trail_minutes, DEFAULT_SCHEDULED_PROMPT.trail_minutes);
    assert_eq!(parse(json!({ "scheduledPromptTrailMinutes": 0 })).scheduled_prompt_trail_minutes, DEFAULT_SCHEDULED_PROMPT.trail_minutes);
}

#[test]
fn 세션_글자_크기_키가_없는_옛_행은_기본_크기로_읽고_고른_크기는_남긴다() {
    assert_eq!(parse(json!({})).session_text_size, SESSION_TEXT_SIZE.default);
    assert_eq!(parse(json!({ "sessionTextSize": 17 })).session_text_size, 17);
}

#[test]
fn 세션_글자_크기_범위_밖이거나_1px_단위가_아닌_값은_행을_버리지_않고_기본_크기로_떨어뜨린다() {
    for size in [json!(SESSION_TEXT_SIZE.min - 1), json!(SESSION_TEXT_SIZE.max + 1), json!(14.5), json!("15")] {
        let settings = parse(json!({ "transcriptionLanguage": "ja", "sessionTextSize": size }));
        assert_eq!(settings.transcription_language, "ja");
        assert_eq!(settings.session_text_size, SESSION_TEXT_SIZE.default);
    }
}

#[test]
fn 끈_팩_키가_없는_옛_행은_모든_팩을_켠_것으로_읽는다() {
    let settings = parse(json!({ "transcriptionLanguage": "en" }));
    assert!(settings.packs_off.is_empty());
    assert_eq!(settings.transcription_language, "en");
}

#[test]
fn 끈_팩_고른_팩은_겹침과_빈_이름만_떼고_남긴다_레포에_지금_없는_이름도_버리지_않는다() {
    let settings = parse(json!({ "packsOff": ["soguem-meeting", " soguem-meeting ", "", "acme-pack"] }));
    assert_eq!(settings.packs_off, ["soguem-meeting", "acme-pack"]);
}

#[test]
fn 끈_팩_이름을_바꾸기_전에_끈_팩은_지금_이름으로_읽는다() {
    let settings = parse(json!({ "packsOff": ["meeting", "soguem-meeting", "calendar", "soguem"] }));
    assert_eq!(settings.packs_off, ["soguem-meeting", "soguem-calendar", "soguem"]);
}

#[test]
fn 끈_팩_모양이_어긋난_값은_행을_버리지_않고_빈_목록으로_떨어뜨린다() {
    let settings = parse(json!({ "transcriptionLanguage": "ja", "packsOff": "meeting" }));
    assert_eq!(settings.transcription_language, "ja");
    assert!(settings.packs_off.is_empty());
}

#[test]
fn 새_설정과_언어가_없는_옛_설정은_영어_고른_언어는_그대로_모르는_값은_영어로_돌린다() {
    assert_eq!(IntegrationSettings::default().locale, Locale::En);
    assert_eq!(parse(json!({})).locale, Locale::En);
    assert_eq!(parse(json!({ "locale": "ko" })).locale, Locale::Ko);
    assert_eq!(parse(json!({ "locale": "ja" })).locale, Locale::En);
}

#[test]
fn 사이드바가_없거나_모양이_어긋난_저장_값은_기본_구조로_읽는다() {
    assert_eq!(parse(json!({})).sidebar, default_sidebar());
    assert_eq!(parse(json!({ "sidebar": "깨진 값" })).sidebar, default_sidebar());
}
