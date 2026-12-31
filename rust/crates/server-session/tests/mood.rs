mod workspace;

use std::rc::Rc;

use indexmap::IndexSet;
use server_session::{session_indicator, session_mood};
use shared_protocol::{SessionMood, SessionMoodKind};
use shared_session::{ConversationModel, LiveSessionPhase, PendingInteraction, SessionRowIndicator};
use workspace::korean;

const EXITED: LiveSessionPhase = LiveSessionPhase::Exited { code: 0 };

fn waiting(count: usize) -> ConversationModel {
    let request = Rc::new(PendingInteraction::McpApproval { request_id: "mcp-approval:docs".to_owned(), server: "docs".to_owned() });
    ConversationModel { pending: vec![request; count], ..Default::default() }
}

fn mood(kind: SessionMoodKind, label: &str) -> SessionMood {
    SessionMood { kind, label: label.to_owned() }
}

fn unseen(ids: &[&str]) -> IndexSet<String> {
    ids.iter().map(|id| (*id).to_owned()).collect()
}

#[test]
fn 기동_실패가_먼저이고_끝난_세션은_대기_중인_요청이_남아_있어도_끝난_것이다() {
    assert_eq!(session_indicator(Some("spawn ENOENT"), EXITED, &waiting(0)), SessionRowIndicator::Failed);
    assert_eq!(session_indicator(None, EXITED, &waiting(1)), SessionRowIndicator::Ended);
}

#[test]
fn 사람_판단을_기다리면_응답_중이어도_입력_필요다() {
    assert_eq!(session_indicator(None, LiveSessionPhase::AwaitingDecision, &waiting(0)), SessionRowIndicator::NeedsInput);
    assert_eq!(session_indicator(None, LiveSessionPhase::Working, &waiting(1)), SessionRowIndicator::NeedsInput);
    assert_eq!(session_indicator(None, LiveSessionPhase::Working, &waiting(0)), SessionRowIndicator::Working);
    assert_eq!(session_indicator(None, LiveSessionPhase::Ready, &waiting(0)), SessionRowIndicator::None);
}

#[test]
fn 세션이_없거나_모두_쉬면_쉬는_중이다() {
    korean();
    assert_eq!(session_mood::<&str>(&[], &unseen(&[])), mood(SessionMoodKind::Resting, "쉬는 중"));
    let quiet = [("a", SessionRowIndicator::None), ("b", SessionRowIndicator::Ended)];
    assert_eq!(session_mood(&quiet, &unseen(&[])).kind, SessionMoodKind::Resting);
}

#[test]
fn 사람_손이_필요한_것이_먼저다_판단_대기_기동_실패_작업_중의_차례() {
    korean();
    let sessions = [
        ("a", SessionRowIndicator::Working),
        ("b", SessionRowIndicator::Failed),
        ("c", SessionRowIndicator::NeedsInput),
        ("d", SessionRowIndicator::NeedsInput),
    ];
    assert_eq!(session_mood(&sessions, &unseen(&[])), mood(SessionMoodKind::Needs, "판단 대기 2건"));
    assert_eq!(session_mood(&sessions[..2], &unseen(&[])), mood(SessionMoodKind::Failed, "기동하지 못한 세션 있음"));
    assert_eq!(session_mood(&sessions[..1], &unseen(&[])), mood(SessionMoodKind::Working, "작업 중"));
    let two = [("a", SessionRowIndicator::Working), ("e", SessionRowIndicator::Working)];
    assert_eq!(session_mood(&two, &unseen(&[])).label, "작업 2건 진행 중");
}

#[test]
fn 응답을_마쳤는데_아직_보지_않은_세션이_있으면_방금_끝냄이다_보면_쉬는_중으로_돌아간다() {
    korean();
    let sessions = [("a", SessionRowIndicator::None)];
    assert_eq!(session_mood(&sessions, &unseen(&["a"])), mood(SessionMoodKind::Done, "방금 끝냄"));
    assert_eq!(session_mood(&sessions, &unseen(&[])).kind, SessionMoodKind::Resting);
}

#[test]
fn 확인하지_않은_세션이_다시_일하거나_끝났으면_방금_끝냄이_아니다() {
    korean();
    assert_eq!(session_mood(&[("a", SessionRowIndicator::Working)], &unseen(&["a"])).kind, SessionMoodKind::Working);
    assert_eq!(session_mood(&[("a", SessionRowIndicator::Ended)], &unseen(&["a"])).kind, SessionMoodKind::Resting);
}
