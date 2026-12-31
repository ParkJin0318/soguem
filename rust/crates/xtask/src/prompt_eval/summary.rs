use std::rc::Rc;

use agent_drivers::{HeadlessRunner, HeadlessRunnerInit};
use feature_meetings::agent_summarizer::{AgentSummarizer, SummarizerConfiguration, new_summarizer_configuration};
use feature_meetings::app::summary_runner::EngineSummaryRunner;
use feature_meetings::meeting_summary_prompt::{MeetingSummaryPrompt, SummaryPromptInput};
use feature_meetings::ports::MeetingSummarizing;
use feature_meetings::transcript_coverage::{TranscriptCoverage, TranscriptGap};
use indexmap::IndexMap;
use jskit::regex::RegexExt;
use jskit::{Result, Value, bail, err, num, re, text, time, value};
use server_data::sys::{join, tmpdir};
use server_engine::{gate_command_for, server_agents};
use shared_session::AgentKind;
use soguem_tools::SESSION_GATE_ENV;

use super::report::{Metrics, SUMMARY_SCENARIOS};
use crate::agent_checks::{temporary, which};

const CLI_BIN: &str = "SOGUEM_CLI_BIN";
const TITLE: &str = "주간 제품 싱크";
const GLOSSARY: &str = "파이프라인, 리버스 프록시, 베이스라인 프로파일";
const SPEAKERS: [(&str, &str); 2] = [("상대1", "영희"), ("상대2", "철수")];
const FIGURES: [&str; 4] = ["0.3", "2.1초", "1.7초", "236"];
const TRANSCRIPT: &[&str] = &[
    "[00:00] 나: 이번 주 싱크 시작하겠습니다. 안건은 2.8 배포 일정, 콜드 스타트 회귀, 그리고 주문 화면 크래시입니다.",
    "[00:14] 영희: 배포부터 말씀드리면 QA 가 수요일 오후 3시에 끝납니다. 그래서 스토어 제출은 목요일 오전으로 잡았으면 합니다.",
    "[00:31] 나: 목요일 오전 제출로 가죠. 단계 배포는 10퍼센트로 시작하고 금요일에 크래시율 보고 50퍼센트로 올립니다.",
    "[00:47] 철수: 크래시율 기준은 지난번처럼 0.3퍼센트 미만이면 올리는 걸로 할까요?",
    "[00:55] 나: 네, 0.3퍼센트 미만이면 올립니다. 넘으면 월요일에 다시 봅니다.",
    "[01:08] 영희: 다음은 콜드 스타트입니다. 2.7 에서 중간값이 1.5초였는데 2.8 베타에서 2.1초로 늘었습니다.",
    "[01:22] 철수: 원인은 홈 피드 모듈이 파이브라인 초기화를 메인 스레드에서 하는 겁니다. 베이스라인 프로파일도 2.6 이후로 다시 안 떴고요.",
    "[01:41] 나: 초기화를 백그라운드로 옮기는 건 얼마나 걸립니까?",
    "[01:47] 철수: 이틀이면 됩니다. 수요일까지 PR 올리겠습니다.",
    "[01:55] 영희: 베이스라인 프로파일은 제가 CI 에 다시 붙이겠습니다. 이번 배포에는 못 넣고 2.9 에 들어갑니다.",
    "[02:10] 나: 그러면 2.8 은 초기화만 고쳐서 나가고, 목표는 1.7초 이하로 잡죠.",
    "[02:21] 철수: 1.7초 이하, 알겠습니다. 측정은 Pixel 6 기준 30회 중간값으로 하겠습니다.",
    "[02:34] 영희: 주문 화면 크래시는 지난주에 236건 올라왔습니다. 대부분 안드로이드 13 이고 웹뷰에서 뒤로 가기를 누를 때입니다.",
    "[02:52] 나: 리버스 프로 시청 설정을 바꾼 뒤부터 아닌가요?",
    "[03:05] 철수: 그 가능성이 있습니다. 서버쪽에 확인을",
    "⟨전사 없음 · 52초⟩",
    "[03:57] 영희: …그래서 일단 클라이언트에서는 널 체크를 넣는 임시 조치를 하고, 근본 원인은 서버 응답을 받아 보고 정하겠습니다.",
    "[04:12] 나: 임시 조치는 이번 배포에 넣읍시다. 영희 님이 화요일까지 가능할까요?",
    "[04:20] 영희: 화요일까지 넣겠습니다.",
    "[04:26] 나: 서버쪽 확인은 제가 오늘 중으로 백엔드 채널에 올리겠습니다.",
    "[04:35] 철수: 하나만 더요. 다음 주 싱크는 제가 휴가라 수요일로 옮길 수 있을까요?",
    "[04:43] 나: 네, 다음 주는 수요일 오전 10시로 옮기겠습니다. 이상입니다.",
];

pub fn transcript() -> String {
    TRANSCRIPT.join("\n")
}

pub fn prompt() -> String {
    let coverage = TranscriptCoverage { duration: 660.0, gaps: vec![TranscriptGap { start: 185.0, end: 237.0 }], recovered_seconds: 0.0 };
    MeetingSummaryPrompt::build(SummaryPromptInput {
        title: TITLE,
        transcript: &transcript(),
        glossary: GLOSSARY,
        speaker_names: &SPEAKERS.iter().map(|(label, name)| ((*label).to_owned(), (*name).to_owned())).collect(),
        coverage: Some(&coverage),
        language: Some("ko"),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub title: String,
    pub body: String,
}

pub fn sections(summary: &str) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    for line in summary.split('\n') {
        if let Some(title) = re!(r"^##\s+(.+)$").group(line, 1) {
            out.push(Section { title: text::trim(&title).to_owned(), body: String::new() });
        } else if let Some(section) = out.last_mut() {
            section.body.push_str(line);
            section.body.push('\n');
        }
    }
    out
}

fn times(text: &str) -> Vec<String> {
    re!(r"\[([0-9]{2}:[0-9]{2})\]").captures_iter(text).map_while(|found| found.ok()).map(|found| found[1].to_owned()).collect()
}

pub fn summary_metrics(summary: &str) -> Metrics {
    let parts = sections(summary);
    let titles: Vec<&str> = parts.iter().map(|part| part.title.as_str()).collect();
    let (known, cited) = (times(&transcript()), times(summary));
    let metrics = [
        ("chars", value!(text::len(summary))),
        ("sections", value!(titles.join(" > "))),
        ("hasCore", value!(titles.contains(&"핵심 요약"))),
        ("hasFollowUps", value!(titles.contains(&"후속 조치"))),
        ("emptySections", value!(parts.iter().filter(|part| text::trim(&part.body).is_empty()).count())),
        ("citedTimes", value!(cited.len())),
        ("inventedTimes", value!(cited.iter().filter(|time| !known.contains(time)).count())),
        ("keptFigures", value!(FIGURES.iter().filter(|figure| summary.contains(*figure)).count())),
        ("usedDictionary", value!(summary.contains("리버스 프록시") || !summary.contains("리버스 프로 시청"))),
    ];
    metrics.into_iter().map(|(name, metric)| (name.to_owned(), metric)).collect()
}

pub fn minutes_since(started: i64) -> Value {
    value!(num::round((time::now_ms() - started) as f64 / 600.0) / 100.0)
}

pub async fn summary_scenario(name: &str, agent: Option<AgentKind>, model: Option<String>, shim: &str) -> Result<Metrics> {
    if !SUMMARY_SCENARIOS.contains(&name) {
        bail!("모르는 요약 시나리오: {name}");
    }
    let pinned = agent.unwrap_or(AgentKind::Claude);
    let executable = which(pinned.as_str()).ok_or_else(|| err!("{pinned} 를 찾지 못했습니다"))?;
    let (_folder, home) = temporary("summary-eval-")?;
    let shim = shim.to_owned();
    let runner = HeadlessRunner::new(HeadlessRunnerInit {
        default_cwd: Some(tmpdir()),
        host_environment: Some(Rc::new(move |run_id, _| {
            IndexMap::from([(CLI_BIN.to_owned(), shim.clone()), (SESSION_GATE_ENV.to_owned(), run_id.to_owned())])
        })),
        gate_command: Some(Rc::new(|env| Some(gate_command_for(env, None)))),
        ..HeadlessRunnerInit::new(server_agents(Some(&join(&[&home, "agy-workspace"]))))
    });
    let configured = new_summarizer_configuration(&executable);
    let configuration = SummarizerConfiguration {
        agent: Some(pinned),
        model: model.clone().unwrap_or_else(|| configured.model.clone()),
        working_directory: Some(tmpdir()),
        ..configured
    };
    let summarizer = AgentSummarizer::new(configuration, Rc::new(EngineSummaryRunner::new(runner)));
    let started = time::now_ms();
    let (summary, failure) = match summarizer.summarize(&prompt(), TITLE).await {
        Ok(result) => (result.summary, String::new()),
        Err(error) => (String::new(), error.message()),
    };
    let ran = [
        ("agent", value!(pinned)),
        ("model", value!(model.as_deref().unwrap_or("(기본)"))),
        ("summarized", value!(failure.is_empty() && !summary.is_empty())),
        ("failure", value!(failure)),
        ("minutes", minutes_since(started)),
    ];
    Ok(ran.into_iter().map(|(name, metric)| (name.to_owned(), metric)).chain(summary_metrics(&summary)).collect())
}
