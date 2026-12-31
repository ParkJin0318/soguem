use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures::FutureExt;
use futures::future::LocalBoxFuture;
use jskit::{Num, Result, Value, json, time};
use serde::Serialize;
use shared_base::minute_second;
use shared_protocol::protocol::{
    DiarizationStatus, KnowledgeTextPart, MeetingChip, MeetingChipRole, MeetingDetail, MeetingFailure, MeetingHeaderRow, MeetingItemRow, MeetingLevelEvent,
    MeetingListRow, MeetingPrompt, MeetingPromptKind, MeetingRetry, MeetingStartReply, MeetingStatus, MeetingStopReply, MeetingSummaryValue,
    MeetingTranscriptValue, MeetingsHealthValue, MeetingsListValue, MeetingsSessionValue, RecordingClock, RecordingHealth, RecordingHealthLevel,
    RecordingPhase, RecordingTrack, RecordingTrackState, SpeakerColor, SpeakerEntry, TranscriptLine, TranscriptMissingLine, TranscriptSpokenLine,
};
use ui_base::{ClaimedTopics, DaemonClient, Incoming, answer_intents, claim_topics_above, fixture_scene, later, sleep};

use crate::fixture_route::FIXTURE_MEETING_ID;

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

const TITLE: &str = "주간 싱크 — 위젯 개편";

#[derive(Clone, Copy, PartialEq)]
enum Fault {
    MicLost,
    MicGaveUp,
    Interrupted,
}

struct Scene {
    name: String,
    phase: RecordingPhase,
    fault: Option<Fault>,
    clock: Option<RecordingClock>,
    prompt: Option<MeetingPrompt>,
}

#[derive(Clone)]
struct Stage {
    topics: ClaimedTopics,
    scene: Rc<RefCell<Scene>>,
}

fn whole_second(ms: i64) -> String {
    let text = time::iso(ms);
    match text.split_once('.') {
        Some((head, _)) => format!("{head}Z"),
        None => text,
    }
}

fn clock_from(ms: i64) -> RecordingClock {
    RecordingClock {
        meeting_id: FIXTURE_MEETING_ID.to_owned(),
        title: TITLE.to_owned(),
        started_at: whole_second(ms),
        paused_seconds: Num(0.0),
        paused_since: None,
    }
}

fn ok_health(label: &str, brief: Option<&str>, tracks: Vec<RecordingTrack>) -> RecordingHealth {
    RecordingHealth { level: RecordingHealthLevel::Ok, label: label.to_owned(), brief: brief.map(str::to_owned), detail: None, retry_mic: None, tracks }
}

fn track(name: &str, state: RecordingTrackState, label: &str) -> RecordingTrack {
    RecordingTrack { name: name.to_owned(), state, label: label.to_owned() }
}

fn lost_mic() -> Vec<RecordingTrack> {
    vec![track("마이크", RecordingTrackState::Lost, "끊김"), track("상대 소리", RecordingTrackState::Active, "소리 들어옴")]
}

fn fault_health(fault: Fault) -> RecordingHealth {
    let (label, detail, retry_mic, tracks) = match fault {
        Fault::Interrupted => {
            ("녹음이 중단되었습니다", "녹음기가 예고 없이 끝났습니다. [녹음 종료]를 눌러 이 미팅을 닫고 다시 시작해 주십시오.", None, Vec::new())
        }
        Fault::MicLost => (
            "마이크 입력이 끊겼습니다",
            "마이크에서 5초 넘게 아무것도 넘어오지 않습니다. 입력 장치가 바뀌었거나 연결이 끊겼을 수 있습니다. 앱이 마이크를 다시 켜 보는 중일 수 있습니다. 계속되면 녹음을 종료하고 다시 시작해 주십시오.",
            None,
            lost_mic(),
        ),
        Fault::MicGaveUp => (
            "마이크 녹음을 포기합니다",
            "마이크를 여러 번 다시 켜 보았지만 켜지지 않아 마이크 소리가 녹음되지 않고 있습니다. 입력 장치를 확인한 뒤 미팅 화면의 [다시 시도]를 눌러 주십시오.",
            Some(true),
            lost_mic(),
        ),
    };
    RecordingHealth { level: RecordingHealthLevel::Error, label: label.to_owned(), brief: None, detail: Some(detail.to_owned()), retry_mic, tracks }
}

fn chip(label: &str, role: MeetingChipRole) -> MeetingChip {
    MeetingChip { label: label.to_owned(), role }
}

fn header(id: &str, title: &str, is_first: bool) -> MeetingListRow {
    MeetingListRow::Header(MeetingHeaderRow { id: id.to_owned(), title: title.to_owned(), is_first })
}

fn item(id: &str, title: &str, status: MeetingStatus, chip: MeetingChip, shows_chip: bool, meta_text: &str) -> MeetingItemRow {
    MeetingItemRow {
        id: id.to_owned(),
        title: title.to_owned(),
        status,
        chip,
        shows_chip,
        meta_text: meta_text.to_owned(),
        preview: None,
        r#match: None,
        loss_label: None,
        rev: 1,
    }
}

fn recording_item(meta_text: &str) -> MeetingListRow {
    MeetingListRow::Meeting(item(FIXTURE_MEETING_ID, TITLE, MeetingStatus::Recording, chip("녹음 중", MeetingChipRole::Accent), true, meta_text))
}

impl Scene {
    fn open(name: String) -> Self {
        let now = time::now_ms();
        let started_ago = if name == "long" { 3_787 } else { 754 };
        let phase = match name.as_str() {
            "scheduled" | "call" | "list" | "failed" | "setup" => RecordingPhase::Idle,
            "paused" => RecordingPhase::Paused,
            "starting" => RecordingPhase::Starting,
            "finishing" => RecordingPhase::Finishing,
            _ => RecordingPhase::Recording,
        };
        let fault = match name.as_str() {
            "miclost" => Some(Fault::MicLost),
            "micgaveup" => Some(Fault::MicGaveUp),
            "interrupted" => Some(Fault::Interrupted),
            _ => None,
        };
        let clock = (!matches!(phase, RecordingPhase::Idle | RecordingPhase::Starting))
            .then(|| RecordingClock { paused_since: (phase == RecordingPhase::Paused).then(|| time::iso(now)), ..clock_from(now - started_ago * 1000) });
        let prompt = match name.as_str() {
            "scheduled" => {
                Some(MeetingPrompt {
                    kind: MeetingPromptKind::Scheduled, title: "주간 싱크 · 14:00".to_owned(), dismiss_label: "이번 회의는 무시".to_owned()
                })
            }
            "call" => {
                Some(MeetingPrompt {
                    kind: MeetingPromptKind::Call, title: "Google Meet — 주간 싱크".to_owned(), dismiss_label: "이번 통화는 무시".to_owned()
                })
            }
            _ => None,
        };
        Scene { name, phase, fault, clock, prompt }
    }

    fn busy(&self) -> bool {
        self.name == "busy"
    }

    fn listing(&self) -> bool {
        matches!(self.name.as_str(), "list" | "failed" | "setup" | "busy")
    }

    fn health(&self) -> Option<RecordingHealth> {
        match self.phase {
            RecordingPhase::Idle => return None,
            RecordingPhase::Starting => return Some(ok_health("녹음을 준비하고 있습니다", Some("준비 중"), Vec::new())),
            RecordingPhase::Finishing => return Some(ok_health("녹음을 마무리하고 있습니다", Some("마무리 중"), Vec::new())),
            RecordingPhase::Recording | RecordingPhase::Paused => {}
        }
        if let Some(fault) = self.fault {
            return Some(fault_health(fault));
        }
        if self.phase == RecordingPhase::Paused {
            return Some(ok_health("일시 중지했습니다", Some("일시 중지"), Vec::new()));
        }
        let tracks = vec![track("마이크", RecordingTrackState::Active, "소리 들어옴"), track("상대 소리", RecordingTrackState::Quiet, "조용함")];
        Some(ok_health("정상적으로 녹음하고 있습니다", None, tracks))
    }

    fn list(&self) -> MeetingsListValue {
        let recording = self.phase != RecordingPhase::Idle;
        if !self.listing() {
            let rows = if recording { vec![header("header-today", "오늘", true), recording_item("10월 12일 14:00")] } else { Vec::new() };
            return MeetingsListValue { count: i64::from(recording), rows };
        }
        let mut rows = vec![header("header-today", "오늘", true)];
        if self.busy() && recording {
            rows.push(recording_item("10월 21일 14:00"));
        }
        let (status, state_chip, shows_chip) = if self.name == "failed" {
            (MeetingStatus::Failed, chip("실패", MeetingChipRole::Red), true)
        } else {
            (MeetingStatus::Done, chip("완료", MeetingChipRole::Green), false)
        };
        rows.push(MeetingListRow::Meeting(MeetingItemRow {
            preview: Some("버튼 토큰과 간격 규칙을 정했다".to_owned()),
            loss_label: Some("전사 34% 빠짐".to_owned()),
            ..item("fixture-imported", "디자인 시스템 워크숍", status, state_chip, shows_chip, "10월 21일 09:00 · 2시간 23분 · 화자 2")
        }));
        rows.push(MeetingListRow::Meeting(MeetingItemRow {
            preview: Some("배포는 다음 주 화요일로 정했다".to_owned()),
            ..item("fixture-done", "주간 제품 싱크", MeetingStatus::Done, chip("완료", MeetingChipRole::Green), false, "10월 21일 10:30 · 32분 · 화자 4")
        }));
        rows.push(header("header-yesterday", "어제", false));
        rows.push(MeetingListRow::Meeting(item(
            "fixture-working",
            "알림 설정 정리 미팅",
            MeetingStatus::Summarizing,
            chip("정리 중", MeetingChipRole::Accent),
            true,
            "10월 20일 16:00 · 58분",
        )));
        MeetingsListValue { count: if self.busy() { 4 } else { 3 }, rows }
    }

    fn session(&self) -> MeetingsSessionValue {
        let setup = self.name == "setup";
        MeetingsSessionValue {
            phase: self.phase,
            recording: self.clock.clone(),
            prompt: self.prompt.clone(),
            model_ready: true,
            diarization: setup.then(|| DiarizationStatus {
                is_ready: false,
                status: "준비되지 않음".to_owned(),
                detail: Some("화자 구분 모델을 받지 못했습니다.".to_owned()),
                help: "설정의 미팅 카드에서 설치합니다.".to_owned(),
            }),
            notices: if setup {
                vec!["전사 환경이 설치되지 않았습니다. 설정의 미팅 카드에서 설치해 주십시오.".to_owned()]
            } else {
                Vec::new()
            },
        }
    }
}

fn found(query: String) -> MeetingsListValue {
    let part = |text: &str| KnowledgeTextPart { text: text.to_owned(), mark: None };
    let row = MeetingItemRow {
        r#match: Some(vec![
            part("… 카드 안 여백은 16, "),
            KnowledgeTextPart { text: query, mark: Some(true) },
            part(" 사이는 24 로 정리하겠습니다. 긴 줄이 어떻게 꺾이는지 보려고"),
        ]),
        ..item(
            "fixture-imported",
            "디자인 시스템 워크숍",
            MeetingStatus::Done,
            chip("완료", MeetingChipRole::Green),
            false,
            "10월 21일 09:00 · 2시간 23분 · 화자 2",
        )
    };
    MeetingsListValue { count: 1, rows: vec![header("header-today", "오늘", true), MeetingListRow::Meeting(row)] }
}

fn answered(value: impl Serialize, ms: u32) -> Option<LocalBoxFuture<'static, Result<Value>>> {
    Some(later(Ok(json::to_value(value)), ms).boxed_local())
}

fn text_of(args: &Value, name: &str) -> String {
    args.get(name).and_then(Value::as_str).unwrap_or_default().to_owned()
}

impl Stage {
    fn publish(&self) {
        let (list, session, health) = {
            let scene = self.scene.borrow();
            (scene.list(), scene.session(), MeetingsHealthValue { recording: scene.health() })
        };
        self.topics.state("meetings.list", list);
        self.topics.state("meetings.session", session);
        self.topics.state("meetings.health", health);
    }

    fn change(&self, change: impl FnOnce(&mut Scene)) {
        change(&mut self.scene.borrow_mut());
        self.publish();
    }

    fn change_after(&self, ms: u32, change: impl FnOnce(&mut Scene) + 'static) {
        let stage = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            sleep(ms).await;
            stage.change(change);
        });
    }

    fn sound(&self) {
        let stage = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let mut tick = 0.0_f64;
            loop {
                sleep(60).await;
                {
                    let scene = stage.scene.borrow();
                    if !matches!(scene.phase, RecordingPhase::Recording | RecordingPhase::Paused) || scene.fault.is_some() {
                        continue;
                    }
                }
                tick += 1.0;
                let phrase = (tick / 9.0).sin().max(0.0);
                let level = phrase * (0.25 + 0.75 * ((tick * 1.7).sin() * (tick * 0.63).cos()).abs());
                let value = json::to_value(MeetingLevelEvent { level: Num(level) }).into();
                stage.topics.receive(Incoming::Event { topic: "meetings.level".to_owned(), value });
            }
        });
    }

    fn answer(&self, name: &str, args: &Value) -> Option<LocalBoxFuture<'static, Result<Value>>> {
        let (listing, failed) = {
            let scene = self.scene.borrow();
            (scene.listing(), scene.name == "failed")
        };
        match name {
            "meetings.start" => {
                self.change(|scene| {
                    scene.prompt = None;
                    scene.phase = RecordingPhase::Starting;
                });
                self.change_after(900, |scene| {
                    scene.clock = Some(clock_from(time::now_ms()));
                    scene.phase = RecordingPhase::Recording;
                });
                answered(MeetingStartReply { meeting_id: Some(FIXTURE_MEETING_ID.to_owned()) }, 160)
            }
            "meetings.pause" => {
                self.change(|scene| {
                    if let Some(clock) = &mut scene.clock {
                        clock.paused_since = Some(time::iso(time::now_ms()));
                    }
                    scene.phase = RecordingPhase::Paused;
                });
                answered(Value::Null, 160)
            }
            "meetings.resume" => {
                self.change(|scene| {
                    if let Some(clock) = &mut scene.clock
                        && let Some(since) = clock.paused_since.take().and_then(|since| time::parse(&since))
                    {
                        clock.paused_seconds = Num(clock.paused_seconds.0 + (time::now_ms() - since) as f64 / 1000.0);
                    }
                    scene.phase = RecordingPhase::Recording;
                });
                answered(Value::Null, 160)
            }
            "meetings.stop" => {
                self.change(|scene| scene.phase = RecordingPhase::Finishing);
                self.change_after(1400, |scene| {
                    scene.clock = None;
                    scene.phase = RecordingPhase::Idle;
                });
                answered(MeetingStopReply { meeting_id: Some(FIXTURE_MEETING_ID.to_owned()) }, 1400)
            }
            "meetings.retryMic" => {
                self.change(|scene| scene.fault = Some(Fault::MicLost));
                self.change_after(1500, |scene| scene.fault = None);
                answered(Value::Null, 160)
            }
            "meetings.detail" if listing => answered(detail(&text_of(args, "id"), failed), 60),
            "meetings.search" if listing => answered(found(text_of(args, "query")), 80),
            "meetings.dismissPrompt" => {
                self.change(|scene| scene.prompt = None);
                answered(Value::Null, 160)
            }
            _ => None,
        }
    }
}

pub fn install(client: &DaemonClient) {
    if INSTALLED.replace(true) {
        return;
    }
    let scene = Scene::open(fixture_scene("recording"));
    let drops = scene.name == "drop";
    let topics = claim_topics_above(client, |topic| topic.starts_with("meetings."), 1_000_000);
    let stage = Stage { topics, scene: Rc::new(RefCell::new(scene)) };
    stage.publish();
    if drops {
        stage.change_after(3000, |scene| scene.fault = Some(Fault::MicLost));
    }
    stage.sound();
    answer_intents(client, move |name, args| stage.answer(name, args));
}

const SPEAKERS: [(&str, SpeakerColor, &str); 2] = [("화자 1", SpeakerColor::Blue, "홍길동"), ("화자 2", SpeakerColor::Green, "")];

const SAID: [&str; 4] = [
    "버튼 토큰부터 보겠습니다. 지금 높이가 세 단계인데 목록 열에서는 작은 것만 씁니다.",
    "네, 목록 열·세션·도구 막대는 28이고 본문 폼은 32로 맞추면 됩니다.",
    "간격은 4px 눈금만 쓰기로 하죠. 6은 칩 안쪽처럼 꼭 필요한 데만 남기고요.",
    "그러면 카드 안 여백은 16, 구역 사이는 24로 정리하겠습니다. 긴 줄이 어떻게 꺾이는지 보려고 이 줄은 일부러 길게 적었습니다 — 좁은 칸에서도 낱말 가운데서 끊기지 않아야 합니다.",
];

const SUMMARY: &str = "## 결정 사항\n\n- 컨트롤 높이는 목록 열·세션·도구 막대에서 28, 본문 폼에서 32 로 둔다 ([02:16](#meeting-time:136))\n- 간격은 4px 눈금만 쓴다\n\n## 논의\n\n버튼 토큰과 간격 규칙을 정했다. 카드 안 여백은 16, 구역 사이는 24 다.\n\n## 할 일\n\n- [ ] 홍길동 — 토큰 표를 문서에 옮긴다\n- [ ] 화자 2 — 목록 행의 밀도를 다시 잰다\n";

fn transcript_line(index: i64) -> TranscriptLine {
    let start = (index * 17) as f64;
    if index == 7 {
        let label = format!("{} ~ {} 구간이 비었습니다 (1분 35초)", minute_second(start), minute_second(start + 95.0));
        return TranscriptLine::Missing(TranscriptMissingLine { index, start: Num(start), label });
    }
    let (label, color, name) = SPEAKERS[usize::from(index % 3 != 0)];
    TranscriptLine::Spoken(TranscriptSpokenLine {
        index,
        time: minute_second(start),
        start: Num(start),
        seekable: true,
        speaker: Some(label.to_owned()),
        speaker_name: Some(if name.is_empty() { label } else { name }.to_owned()),
        color: Some(color),
        text: SAID[index as usize % SAID.len()].to_owned(),
    })
}

fn detail(id: &str, failed: bool) -> MeetingDetail {
    let second = id == "fixture-done";
    let title = match id {
        "fixture-done" => "주간 제품 싱크",
        "fixture-working" => "알림 설정 정리 미팅",
        _ => "디자인 시스템 워크숍",
    };
    let bare = MeetingDetail {
        id: id.to_owned(),
        title: title.to_owned(),
        status: MeetingStatus::Done,
        chip: chip("완료", MeetingChipRole::Green),
        meta_text: if second { "10월 21일 10:30 · 32분 · 화자 4" } else { "10월 21일 09:00 · 2시간 23분 · 화자 2" }.to_owned(),
        guidance: None,
        failure: None,
        has_content: false,
        can_reprocess: false,
        normalize_retry: None,
        has_summary: false,
        has_transcript: false,
        summary: MeetingSummaryValue::default(),
        transcript: MeetingTranscriptValue::default(),
        audio_path: None,
    };
    if id == "fixture-working" {
        return MeetingDetail {
            status: MeetingStatus::Summarizing,
            chip: chip("정리 중", MeetingChipRole::Accent),
            meta_text: "10월 20일 16:00 · 58분".to_owned(),
            guidance: Some("요약을 만들고 있습니다. 끝나면 여기에 보입니다.".to_owned()),
            ..bare
        };
    }
    if failed && !second {
        return MeetingDetail {
            status: MeetingStatus::Failed,
            chip: chip("실패", MeetingChipRole::Red),
            meta_text: "10월 21일 09:00 · 2시간 23분".to_owned(),
            failure: Some(MeetingFailure {
                reason: "전사에 실패했습니다.\n전사 환경이 응답하지 않았습니다.".to_owned(),
                retry: Some(MeetingRetry { label: "전사부터 다시".to_owned(), help: "녹음 파일로 전사부터 다시 합니다.".to_owned() }),
            }),
            can_reprocess: true,
            ..bare
        };
    }
    let speakers = SPEAKERS.map(|(label, color, name)| SpeakerEntry { label: label.to_owned(), color, name: name.to_owned(), placeholder: label.to_owned() });
    MeetingDetail {
        has_content: true,
        can_reprocess: true,
        has_summary: true,
        has_transcript: true,
        audio_path: Some(format!("/tmp/soguem-fixture/{id}.m4a")),
        normalize_retry: (!second)
            .then(|| MeetingRetry {
                label: "음량 맞춰 다시 전사".to_owned(), help: "작게 잡힌 목소리 구간을 키워 전사부터 다시 합니다.".to_owned()
            }),
        summary: MeetingSummaryValue { markdown: Some(SUMMARY.to_owned()) },
        transcript: MeetingTranscriptValue {
            lines: (0..60).map(transcript_line).collect(),
            speakers: speakers.to_vec(),
            diarization_note: Some("화자 구분은 자동 추정입니다.".to_owned()),
            coverage_note: (!second).then(|| "전사가 34% 비었습니다 — 작게 잡힌 구간일 수 있습니다.".to_owned()),
        },
        ..bare
    }
}
