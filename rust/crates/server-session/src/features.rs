use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::rc::Rc;

use agent_drivers::{AgentError, AgentErrorCode, ForkPoint, SessionAbilities, SessionOpen, TaskOutput};
use jskit::{Result, string_enum, text};
use shared_base::t;
use shared_session::{ConversationContent, ConversationHandoff, ConversationItem, conversation_handoff};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fidelity {
    Native,
    Emulated,
    Unavailable,
}

string_enum! {
    pub enum SessionFeature {
        Branch = "branch",
        Steering = "steering",
        DenyFeedback = "denyFeedback",
        SideQuestion = "sideQuestion",
        StopTask = "stopTask",
        TaskOutput = "taskOutput",
        FileRewind = "fileRewind",
        Reload = "reload",
        Inspect = "inspect",
        Mcp = "mcp",
        Background = "background",
        Rename = "rename",
    }
}

pub const SESSION_FEATURES: &[SessionFeature] = SessionFeature::ALL;

fn ability(feature: SessionFeature, abilities: &SessionAbilities) -> bool {
    match feature {
        SessionFeature::Branch => abilities.fork,
        SessionFeature::Steering => abilities.steering,
        SessionFeature::DenyFeedback => abilities.deny_feedback,
        SessionFeature::SideQuestion => abilities.side_question,
        SessionFeature::StopTask => abilities.stop_task,
        SessionFeature::TaskOutput => abilities.task_output,
        SessionFeature::FileRewind => abilities.file_rewind,
        SessionFeature::Reload => abilities.reload,
        SessionFeature::Inspect => abilities.inspect,
        SessionFeature::Mcp => abilities.mcp_control,
        SessionFeature::Background => abilities.background,
        SessionFeature::Rename => abilities.rename,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmulationNeed {
    Runner,
    Host,
    Cli,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeatureEmulation {
    pub how: &'static str,
    pub needs: Option<EmulationNeed>,
}

pub fn feature_emulation(feature: SessionFeature) -> Option<FeatureEmulation> {
    let (how, needs) = match feature {
        SessionFeature::Branch => ("앞 대화를 글로 묶어 새 세션에 건넨다(`rust/crates/shared-session/src/handoff.rs`)", None),
        SessionFeature::Steering => ("두 번째 프롬프트로 보낸다 — 도는 턴에 합쳐지거나 다음 턴이 된다", None),
        SessionFeature::DenyFeedback => ("거부한 뒤 그 말을 도는 턴에 바로 보낸다", None),
        SessionFeature::SideQuestion => ("지금까지의 대화를 글로 실은 도구 없는 사람 없는 런에 묻는다", Some(EmulationNeed::Runner)),
        SessionFeature::StopTask => ("에이전트에게 제 도구로 멈추라고 시킨다", None),
        SessionFeature::TaskOutput => ("에이전트가 알린 출력 파일의 끝, 없으면 그 작업을 띄운 호출의 결과를 읽는다", None),
        SessionFeature::FileRewind => ("앱이 사람 턴마다 찍은 git 지점으로 되돌린다", Some(EmulationNeed::Host)),
        SessionFeature::Reload => ("같은 대화를 이어 받아 세션을 다시 띄운다", Some(EmulationNeed::Host)),
        SessionFeature::Mcp => {
            ("그 에이전트의 CLI 로 목록을 읽고 켜고 끈다(다음 세션부터 든다). 세션에 실은 앱 서버는 관문이 그 호출을 막아 끈다", Some(EmulationNeed::Cli))
        }
        SessionFeature::Rename => ("제목은 앱의 탭 행이 쥔다 — 그 에이전트의 지난 세션 목록에는 에이전트가 지은 제목이 남는다", Some(EmulationNeed::Host)),
        SessionFeature::Inspect | SessionFeature::Background => return None,
    };
    Some(FeatureEmulation { how, needs })
}

#[derive(Clone, Copy, Debug)]
pub struct FidelityContext {
    pub running: bool,
    pub abilities: SessionAbilities,
    pub runner: bool,
    pub cli: bool,
}

pub fn feature_fidelity(feature: SessionFeature, context: &FidelityContext) -> Fidelity {
    if context.running && ability(feature, &context.abilities) {
        return Fidelity::Native;
    }
    match feature_emulation(feature).map(|emulation| emulation.needs) {
        None => Fidelity::Unavailable,
        Some(Some(EmulationNeed::Runner)) if !context.runner => Fidelity::Unavailable,
        Some(Some(EmulationNeed::Cli)) if !context.cli => Fidelity::Unavailable,
        Some(_) => Fidelity::Emulated,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum BranchPlan {
    Empty,
    Native { point: Option<ForkPoint> },
    Handoff { handoff: ConversationHandoff },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CarrySpan {
    Earlier,
    All,
    Part,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BranchCarry {
    pub items: Vec<Rc<ConversationItem>>,
    pub span: CarrySpan,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Branch {
    Empty,
    Native { open: SessionOpen, carried: BranchCarry },
    Handoff { handoff: ConversationHandoff, carried: BranchCarry },
}

fn main_items(items: &[Rc<ConversationItem>]) -> Vec<Rc<ConversationItem>> {
    items.iter().filter(|item| item.parent_tool_use_id.is_none()).cloned().collect()
}

fn is_user_item(item: &ConversationItem) -> bool {
    matches!(item.content, ConversationContent::User { .. })
}

fn own_user_turn(item: &ConversationItem) -> bool {
    is_user_item(item) && item.carried != Some(true)
}

fn own_turns(items: &[Rc<ConversationItem>]) -> i64 {
    items.iter().filter(|item| own_user_turn(item)).count() as i64
}

pub fn human_turn_point(items: &[Rc<ConversationItem>], item_id: &str) -> Option<ForkPoint> {
    let items = main_items(items);
    let index = items.iter().position(|item| item.id == item_id)?;
    let target = &items[index];
    if !own_user_turn(target) {
        return None;
    }
    Some(match &target.message_id {
        Some(message_id) => ForkPoint::Cursor(message_id.clone()),
        None => ForkPoint::Turn(own_turns(&items[..index])),
    })
}

pub fn branch_plan(items: &[Rc<ConversationItem>], native: bool, before_item_id: Option<&str>) -> Result<BranchPlan> {
    let items = main_items(items);
    let target = match before_item_id {
        None => None,
        Some(id) => {
            let found = items.iter().enumerate().find(|(_, item)| item.id == id).filter(|(_, item)| is_user_item(item));
            Some(found.ok_or_else(|| AgentError::new(AgentErrorCode::NotFound, t!("Couldn't find the point to fork from.")))?)
        }
    };
    let prior = target.map_or(&items[..], |(index, _)| &items[..index]);
    if !prior.iter().any(|item| is_user_item(item)) {
        return Ok(BranchPlan::Empty);
    }
    if native && own_turns(prior) > 0 {
        let point = target.map(|(_, target)| match &target.message_id {
            Some(message_id) => ForkPoint::Cursor(message_id.clone()),
            None => ForkPoint::Turn(own_turns(prior)),
        });
        return Ok(BranchPlan::Native { point });
    }
    Ok(conversation_handoff(prior, None).map_or(BranchPlan::Empty, |handoff| BranchPlan::Handoff { handoff }))
}

pub fn branch_carry(items: &[Rc<ConversationItem>], plan: &BranchPlan, before_item_id: Option<&str>) -> BranchCarry {
    match plan {
        BranchPlan::Empty => return BranchCarry { items: Vec::new(), span: CarrySpan::Earlier },
        BranchPlan::Native { .. } => {
            let carried = items.iter().filter(|item| item.carried == Some(true)).cloned().collect();
            return BranchCarry { items: carried, span: CarrySpan::Earlier };
        }
        BranchPlan::Handoff { .. } => {}
    }
    let cut = before_item_id.and_then(|id| items.iter().position(|item| item.id == id));
    let kept = cut.map_or(items, |cut| &items[..cut]);
    let own = own_turns(&main_items(kept)) > 0;
    let span = match cut {
        None if own => CarrySpan::All,
        None => CarrySpan::Earlier,
        Some(cut) if !own && !items[cut..].iter().any(|item| item.carried == Some(true)) => CarrySpan::Earlier,
        Some(_) => CarrySpan::Part,
    };
    BranchCarry { items: kept.to_vec(), span }
}

pub const TASK_OUTPUT_TAIL: usize = 32 * 1024;

pub fn output_tail(text: &str, cut: bool) -> TaskOutput {
    if text::len(text) > TASK_OUTPUT_TAIL {
        TaskOutput { text: text::slice_from(text, -(TASK_OUTPUT_TAIL as i64)).to_owned(), truncated: true }
    } else {
        TaskOutput { text: text.to_owned(), truncated: cut }
    }
}

pub fn output_file_tail(path: &str) -> Option<TaskOutput> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let start = size.saturating_sub(TASK_OUTPUT_TAIL as u64);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.take(size - start).read_to_end(&mut bytes).ok()?;
    Some(TaskOutput { text: String::from_utf8_lossy(&bytes).into_owned(), truncated: start > 0 })
}

pub fn is_app_tracked_task(task_id: &str) -> bool {
    task_id.starts_with("tool:")
}
