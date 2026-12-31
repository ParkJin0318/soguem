use indexmap::IndexSet;
use shared_base::{t, tc};
use shared_protocol::{SessionMood, SessionMoodKind};
use shared_session::{ConversationModel, LiveSessionPhase, SessionRowIndicator, running_background_count};

pub fn session_indicator(start_error: Option<&str>, phase: LiveSessionPhase, model: &ConversationModel) -> SessionRowIndicator {
    match phase {
        _ if start_error.is_some() => SessionRowIndicator::Failed,
        LiveSessionPhase::Exited { .. } => SessionRowIndicator::Ended,
        LiveSessionPhase::AwaitingDecision => SessionRowIndicator::NeedsInput,
        _ if !model.pending.is_empty() => SessionRowIndicator::NeedsInput,
        LiveSessionPhase::Working => SessionRowIndicator::Working,
        _ if running_background_count(model) > 0 => SessionRowIndicator::Working,
        LiveSessionPhase::Ready => SessionRowIndicator::None,
    }
}

pub fn session_mood<ID: AsRef<str>>(sessions: &[(ID, SessionRowIndicator)], unseen: &IndexSet<String>) -> SessionMood {
    let count = |indicator: SessionRowIndicator| sessions.iter().filter(|session| session.1 == indicator).count();
    let needs = count(SessionRowIndicator::NeedsInput);
    if needs > 0 {
        return SessionMood { kind: SessionMoodKind::Needs, label: t!("{needs} waiting on you", needs = needs) };
    }
    let failed = count(SessionRowIndicator::Failed);
    if failed > 0 {
        let label = if failed > 1 { t!("{failed} failed to start", failed = failed) } else { t!("A session failed to start") };
        return SessionMood { kind: SessionMoodKind::Failed, label };
    }
    let working = count(SessionRowIndicator::Working);
    if working > 0 {
        let label = if working > 1 { t!("{working} in progress", working = working) } else { t!("Working") };
        return SessionMood { kind: SessionMoodKind::Working, label };
    }
    if sessions.iter().any(|(id, indicator)| *indicator == SessionRowIndicator::None && unseen.contains(id.as_ref())) {
        return SessionMood { kind: SessionMoodKind::Done, label: t!("Just finished") };
    }
    SessionMood { kind: SessionMoodKind::Resting, label: tc!("mood", "Idle") }
}
