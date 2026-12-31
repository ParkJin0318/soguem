#[path = "support/home.rs"]
mod home;
mod support;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use agent_drivers::AgentSessionSpec;
use agent_drivers::testing::{FakeAgent, FakeAgentInit};
use feature_meetings::agent_summarizer::{AgentSummarizer, SummarizerConfiguration, new_summarizer_configuration};
use feature_meetings::app::summary_runner::EngineSummaryRunner;
use feature_meetings::meeting_summary_prompt::{MeetingSummaryPrompt, SummaryPromptInput};
use feature_meetings::summary_runner::SummaryRunning;
use feature_meetings::transcript_coverage::{TranscriptCoverage, TranscriptGap};
use indexmap::IndexMap;
use jskit::rt::ready;
use server_engine::{HeadlessRunnerOptions, headless_runner};
use support::run;

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/prompts")
}

fn golden(name: &str, prompt: &str) {
    home::own_home();
    let spec: Rc<RefCell<Option<AgentSessionSpec>>> = Rc::default();
    let agent = FakeAgent::new(FakeAgentInit::default());
    run(async {
        let (seen, given) = (spec.clone(), agent.clone());
        let runner = EngineSummaryRunner::new(headless_runner(HeadlessRunnerOptions {
            environment: Some(Rc::new(|| ready(Ok(Default::default())))),
            connection: Some(Rc::new(move |spec| {
                *seen.borrow_mut() = Some(spec.clone());
                given.clone()
            })),
            ..Default::default()
        }));
        let configuration =
            SummarizerConfiguration { model: "opus".into(), effort: "high".into(), timeout: 30.0, ..new_summarizer_configuration("/bin/claude") };
        runner.run(AgentSummarizer::request(prompt, &configuration)).await.unwrap();
    });
    let append = spec.take().unwrap().system_prompt_append;
    let turn = &agent.prompts.borrow()[0].text;
    let sections: Vec<String> = append.map(|append| format!("===== append =====\n{append}")).into_iter().chain([format!("===== turn =====\n{turn}")]).collect();
    let path = folder().join(format!("{name}.txt"));
    let actual = format!("{}\n", sections.join("\n\n"));
    if std::env::var("UPDATE_GOLDEN").is_ok_and(|value| value == "1") {
        fs::write(&path, &actual).unwrap();
    }
    assert_eq!(actual, fs::read_to_string(&path).unwrap(), "{name}");
}

#[test]
fn meeting_summary() {
    support::korean();
    let names = IndexMap::from([("상대1".to_owned(), "디자이너".to_owned())]);
    let coverage = TranscriptCoverage { duration: 600.0, gaps: vec![TranscriptGap { start: 20.0, end: 62.0 }], recovered_seconds: 0.0 };
    golden(
        "meeting.summary",
        &MeetingSummaryPrompt::build(SummaryPromptInput {
            title: "주간 제품 싱크",
            transcript: "[00:00] 나: 이번 주 배포는 목요일입니다.\n⟨전사 없음 · 42초⟩\n[01:10] 상대1: QA 는 수요일까지 끝냅니다.",
            glossary: "파이프라인, 리버스 프록시",
            speaker_names: &names,
            coverage: Some(&coverage),
            language: Some("ko"),
        }),
    );
}

#[test]
fn meeting_summary_plain() {
    support::korean();
    golden(
        "meeting.summary.plain",
        &MeetingSummaryPrompt::build(SummaryPromptInput {
            title: "1:1",
            transcript: "[00:00] 화자1: 안녕하세요.",
            glossary: "",
            speaker_names: &IndexMap::new(),
            coverage: None,
            language: None,
        }),
    );
}

#[test]
fn 골든_폴더에_사례_없는_파일이_남지_않는다() {
    let crates = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let tests: String = ["server-session/tests/prompts.rs", "soguem-server/tests/onboarding_prompts.rs", "soguem-server/tests/meeting_prompts.rs"]
        .iter()
        .map(|path| fs::read_to_string(crates.join(path)).unwrap())
        .collect();
    let files: BTreeSet<String> = fs::read_dir(folder()).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    assert_eq!(files.len(), 12);
    let orphans: Vec<&String> = files.iter().filter(|file| file.strip_suffix(".txt").is_none_or(|name| !tests.contains(&format!("\"{name}\"")))).collect();
    assert_eq!(orphans, Vec::<&String>::new());
}
