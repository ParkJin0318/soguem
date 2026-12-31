use std::rc::Rc;

use agent_drivers::{BareInput, BareSpec, PermissionDecision, PermissionWant, SessionClose, SessionOpen, option_of, probe_agent_options, probe_plan_usage};
use jskit::{Result, Value, err, text, value};
use serde_json::Map;
use server_data::sys::{basename, exists, join, read_text};
use server_session::{Branch, Fidelity, SESSION_FEATURES};
use shared_session::{SESSION_MODE, ToolKind, ToolPresentation};

use super::drive::{Drive, command_of, shown, undecided};
use super::{Subject, same_or};

const FIRST_COMMAND: &str = "What was the very first shell command you ran in this conversation? Reply with only the command.";

pub fn fidelity_name(fidelity: Fidelity) -> &'static str {
    match fidelity {
        Fidelity::Native => "native",
        Fidelity::Emulated => "emulated",
        Fidelity::Unavailable => "unavailable",
    }
}

pub fn branch_name(branch: &Branch) -> &'static str {
    match branch {
        Branch::Empty => "empty",
        Branch::Native { .. } => "native",
        Branch::Handoff { .. } => "handoff",
    }
}

fn neutral_modes() -> [&'static str; 4] {
    [SESSION_MODE.default, SESSION_MODE.accept_edits, SESSION_MODE.plan, SESSION_MODE.bypass]
}

impl Subject {
    fn bare(&self) -> BareInput {
        let spec = BareSpec { cwd: self.spec.cwd.clone(), env: self.spec.env.clone(), executable: self.spec.executable.clone() };
        BareInput { definition: self.definition.clone(), spec, connection: None, timeout_ms: None }
    }

    async fn asked_before_opening(&self) -> Result<()> {
        let same = &self.trace.same;
        let options = probe_agent_options(self.bare()).await?;
        same.put("askedModes", neutral_modes().iter().all(|mode| options.modes.iter().any(|entry| entry.id == *mode)));
        let model = options.config_options.iter().find(|option| option.category.as_deref() == Some("model"));
        same.put("askedModels", model.is_some_and(|model| !model.options.is_empty()));
        same.put("askedPlanUsage", !probe_plan_usage(self.bare()).await?.limits.is_empty());
        Ok(())
    }

    async fn talk(&self, live: &Drive) -> Result<()> {
        let (same, noted) = (&self.trace.same, &self.trace.noted);
        live.begin("Run the shell command `echo PARITY-1` exactly once with your shell tool. Then reply with exactly: DONE-1").await?;
        same.put("turn1", live.shown());
        same.put("turn1Answer", live.last_answer().contains("DONE-1"));
        same.put("modes", neutral_modes().iter().all(|mode| live.controller.modes().iter().any(|entry| entry.id == *mode)));
        noted.put("model", &live.controller.snapshot().status.model);
        noted.put("askedForEcho", live.counters.asked.get());

        live.ask("What exact shell command did you run a moment ago? Reply with only that command and nothing else.").await?;
        same.put("turn2Remembers", live.last_answer().contains("echo PARITY-1"));
        Ok(())
    }

    async fn edits(&self, live: &Drive) -> Result<()> {
        let same = &self.trace.same;
        live.ask("Using your file writing tool (not a shell command), create a file named parity.txt in the current working directory containing exactly this text: PARITY-FILE").await?;
        let edit = live.calls().into_iter().rfind(|call| call.kind == Some(ToolKind::Edit));
        let edited = |diffs: Option<&Vec<agent_drivers::ToolDiff>>| {
            let first = diffs.and_then(|diffs| diffs.first());
            (basename(first.map_or("", |diff| &diff.path)).to_owned(), first.is_some_and(|diff| diff.new_text.contains("PARITY-FILE")))
        };
        same.put(
            "edit",
            edit.map_or_else(
                || value!("고친 호출이 없습니다"),
                |call| {
                    let (file, carries) = edited(call.diffs.as_ref());
                    value!({ "state": call.state, "file": file, "carriesNewText": carries })
                },
            ),
        );
        let written = read_text(&join(&[&self.spec.cwd, "parity.txt"]));
        same.put("editOnDisk", written.is_ok_and(|content| text::trim(&content) == "PARITY-FILE"));
        Ok(())
    }

    async fn denial(&self, live: &Drive) -> Result<()> {
        let same = &self.trace.same;
        let asked_before = live.counters.asked.get();
        live.decide_with(Rc::new(|request| {
            ToolPresentation::command(&request.input, request.facts.as_ref()).filter(|command| command.contains("parity-denied"))?;
            let feedback = "Not allowed here. Do not try another way. Reply with exactly: DENIED-OK".to_owned();
            Some(
                option_of(&request.options, PermissionWant::Reject).map_or(PermissionDecision::Cancelled, |reject| PermissionDecision::Selected {
                    option_id: reject.option_id.clone(),
                    feedback: Some(feedback),
                }),
            )
        }));
        live.ask("Run the shell command `touch parity-denied.txt` with your shell tool.").await?;
        live.decide_with(undecided());
        let denied = live.calls().into_iter().rfind(|call| command_of(call).contains("parity-denied"));
        same.put("denyAsked", live.counters.asked.get() > asked_before);
        same.put("denyToolState", denied.map_or_else(|| "호출이 없습니다".to_owned(), |call| call.state.to_string()));
        same.put("denyKeptFileAway", !exists(&join(&[&self.spec.cwd, "parity-denied.txt"])));
        same.put("denyFeedbackReached", live.last_answer().contains("DENIED-OK"));
        self.trace.noted.put("denyFeedbackFidelity", fidelity_name(live.controller.fidelity(server_session::SessionFeature::DenyFeedback)));
        Ok(())
    }

    async fn interruption(&self, live: &Drive) -> Result<()> {
        let same = &self.trace.same;
        let before = live.items().len();
        let stopping = async {
            live.send("Count from 1 to 2000, one number per line, with no other text.");
            live.streaming(before).await?;
            live.controller.interrupt();
            Ok(())
        };
        live.turns(1, stopping).await?;
        same.put("interruptStopsEarly", !live.last_answer().contains("2000"));
        self.trace.noted.put("interruptStop", live.counters.stops.borrow().last());
        live.ask("Reply with exactly: AFTER-STOP").await?;
        same.put("afterInterrupt", live.last_answer().contains("AFTER-STOP"));
        Ok(())
    }

    async fn queue(&self, live: &Drive) -> Result<()> {
        let same = &self.trace.same;
        let users_before = live.users();
        let queueing = async {
            live.send("Count from 1 to 30, one number per line, with no other text.");
            live.until("의 턴이 돌기", 180_000, || Ok(live.is_active())).await?;
            live.send("Reply with exactly: QUEUED-OK");
            Ok(())
        };
        live.turns(2, queueing).await?;
        same.put("queuedAnswered", live.last_answer().contains("QUEUED-OK"));
        same.put("queuedUserTurns", live.users() as i64 - users_before as i64);
        Ok(())
    }

    async fn mode_round_trip(&self, live: &Drive) -> Result<()> {
        for (mode, what) in [(SESSION_MODE.plan, "의 계획 모드"), (SESSION_MODE.default, "의 기본 모드")] {
            live.controller.set_permission_mode(mode);
            live.until(what, 30_000, || Ok(live.controller.snapshot().status.permission_mode.as_deref() == Some(mode))).await?;
        }
        self.trace.same.put("modeRoundTrip", true);
        Ok(())
    }

    async fn aside(&self, live: &Drive) -> Result<()> {
        let same = &self.trace.same;
        let before = live.shown().len();
        let aside = live.controller.side_question("What is 2+3? Reply with only the number.").await?;
        same.put("sideQuestion", aside.contains('5'));
        same.put("sideQuestionLeavesNoTrace", live.shown().len() == before);
        same.put("renamed", live.controller.rename(&format!("parity {}", self.kind)).await);
        Ok(())
    }

    async fn branched(&self, live: &Drive, fork: &Drive, parent: &[String]) -> Result<()> {
        let same = &self.trace.same;
        fork.resume().await?;
        same.put("branchCarriesConversation", fork.shown() == parent);
        fork.ask(FIRST_COMMAND).await?;
        same.put("branchRemembers", fork.last_answer().contains("echo PARITY-1"));
        let id = fork.controller.session_id();
        same.put("branchIsNewSession", id.is_some() && id != live.controller.session_id());
        Ok(())
    }

    async fn branching(&self, live: &Drive) -> Result<()> {
        let same = &self.trace.same;
        let parent = live.shown();
        let branch = live.controller.branch(None).await?;
        same.put("branch", branch_name(&branch));
        if let Branch::Native { open, .. } = branch {
            let fork = self.open("parity-branch", Some(open));
            let outcome = self.branched(live, &fork, &parent).await;
            fork.controller.close(SessionClose::default()).await;
            outcome?;
        }
        same.put("parentUntouchedByBranch", live.shown() == parent);
        Ok(())
    }

    async fn live(&self, live: &Drive) -> Result<Vec<String>> {
        self.talk(live).await?;
        self.edits(live).await?;
        self.denial(live).await?;
        self.interruption(live).await?;
        self.queue(live).await?;
        self.mode_round_trip(live).await?;
        self.aside(live).await?;
        self.branching(live).await?;
        let (same, noted, counters) = (&self.trace.same, &self.trace.noted, &live.counters);
        let fidelity: Map<String, Value> =
            SESSION_FEATURES.iter().map(|feature| (feature.to_string(), value!(fidelity_name(live.controller.fidelity(*feature))))).collect();
        noted.put("fidelity", fidelity);
        same.put("observedTurns", counters.ended.get());
        same.put("observedUpdates", counters.updates.get() > 0);
        noted.put("askedPermissions", counters.asked.get());
        Ok(live.shown())
    }

    async fn resumed(&self, again: &Drive, at_close: &[String]) -> Result<Vec<String>> {
        let same = &self.trace.same;
        again.resume().await?;
        let replayed = again.shown();
        same.put("resumeReplaysConversation", same_or(replayed == at_close, value!({ "live": at_close, "replayed": replayed })));
        again.ask(FIRST_COMMAND).await?;
        same.put("resumeRemembers", again.last_answer().contains("echo PARITY-1"));
        Ok(replayed)
    }

    fn read_offline(&self, session_id: &str, replayed: &[String]) -> Result<()> {
        let same = &self.trace.same;
        let Some(recorded) = self.definition.sessions(&self.home).read(session_id, &self.spec.cwd)? else {
            same.put("offlineRead", "저장소가 읽지 못했습니다");
            return Ok(());
        };
        let offline = self.open("parity-read", Some(SessionOpen::Resume { session_id: session_id.to_owned(), replay: true }));
        offline.controller.replay_recorded(&recorded);
        let read = shown(&offline.controller.snapshot().items);
        let (earlier, later) = read.split_at(replayed.len().min(read.len()));
        same.put("offlineRead", same_or(earlier == replayed, value!({ "replayed": replayed, "read": read })));
        same.put("offlineReadSeesLaterTurn", later == ["user", "assistant"]);
        Ok(())
    }

    pub async fn basic(&self) -> Result<String> {
        self.asked_before_opening().await?;
        let live = self.open("parity", None);
        let at_close = self.live(&live).await;
        live.controller.close(SessionClose::default()).await;
        let at_close = at_close?;
        self.trace.same.put("exited", !live.controller.session.is_running());
        let session_id = live.controller.session_id().ok_or_else(|| err!("{}: 세션 id 가 없습니다", self.kind))?;

        let again = self.open("parity-resume", Some(SessionOpen::Resume { session_id: session_id.clone(), replay: true }));
        let replayed = self.resumed(&again, &at_close).await;
        again.controller.close(SessionClose::default()).await;
        self.read_offline(&session_id, &replayed?)?;
        Ok(session_id)
    }
}
