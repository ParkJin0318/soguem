use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use agent_drivers::{AgentDefinition, AgentKind, Agents, BareInput, BareSpec, PlanUsage, RecordPlace, probe_plan_usage, subscription_label};
use futures::future::join_all;
use jskit::rt::{self, Deferred, LocalFuture, boxed, ready};
use jskit::{Result, time};
use server_data::support_directory;
use server_engine::{agent_executable_setting, server_agents};
use server_host::{AppHost, AppModule, BaseServices};
use server_session::{PromptHistory, SessionShellContext, activity_stats, plan_meters, resolve_executable};
use shared_base::t;
use shared_protocol::{UsageActivityValue, UsagePlanState, UsagePlanValue, UsageRange, UsageStateValue, UsageTokensValue, intents, topics};

use crate::ledger::{LedgerScan, LedgerSource, TokenLedger};
use crate::tokens::{TokenSummaryInput, token_summary};

pub const USAGE_MODULE: &str = "usage";

const PLAN_FRESH_MS: i64 = 60_000;
const ACTIVITY_DAYS: i64 = 27 * 7;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

fn executable_missing() -> String {
    t!("Couldn't find the executable. Check the agent's executable in Settings.")
}

pub type PlanProbe = Rc<dyn Fn(Rc<dyn AgentDefinition>) -> LocalFuture<Result<Option<PlanUsage>>>>;

#[derive(Clone, Default)]
pub struct UsageOptions {
    pub agents: Option<Rc<Agents>>,
    pub probe_plan: Option<PlanProbe>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
}

pub fn install(host: &Rc<AppHost>, options: UsageOptions) -> Result<Rc<UsageModule>> {
    UsageModule::new(host, options)
}

pub struct UsageModule {
    host: Weak<AppHost>,
    probe_plan: Option<PlanProbe>,
    agents: Rc<Agents>,
    now: Rc<dyn Fn() -> i64>,
    shell: Rc<SessionShellContext>,
    plans: RefCell<HashMap<AgentKind, UsagePlanValue>>,
    plan_at: RefCell<HashMap<AgentKind, i64>>,
    probing: RefCell<HashMap<AgentKind, Deferred<()>>>,
    ledger: Rc<TokenLedger>,
    scan_run: RefCell<Option<Deferred<()>>>,
    scanned_at: RefCell<Option<String>>,
    scan_error: RefCell<Option<String>>,
    activity: RefCell<Option<UsageActivityValue>>,
    pending: RefCell<Deferred<()>>,
    closed: Cell<bool>,
}

fn sources(agents: &Agents, home: &str) -> Vec<LedgerSource> {
    let place = RecordPlace { home: home.to_owned(), root: None };
    let source = |definition: Rc<dyn AgentDefinition>| {
        let ledgers = definition.usage()?.ledgers(&place)?;
        Some(LedgerSource { agent: definition.kind().as_str().to_owned(), ledgers })
    };
    agents.all().into_iter().filter_map(source).collect()
}

fn scan_error(scan: &LedgerScan) -> Option<String> {
    let detail = scan.error.as_ref().map(|error| format!(" · {error}")).unwrap_or_default();
    (scan.failed > 0).then(|| t!("Couldn't read {failed, plural, one {# record} other {# records}}{detail}", failed = scan.failed, detail = detail))
}

impl UsageModule {
    fn new(host: &Rc<AppHost>, options: UsageOptions) -> Result<Rc<Self>> {
        let agents = options.agents.unwrap_or_else(|| server_agents(None));
        let now = options.now.unwrap_or_else(|| Rc::new(time::now_ms));
        let (recording, home) = (agents.clone(), host.home.clone());
        let module = Rc::new(UsageModule {
            host: Rc::downgrade(host),
            probe_plan: options.probe_plan,
            agents,
            now: now.clone(),
            shell: Rc::new(SessionShellContext::new()),
            plans: RefCell::default(),
            plan_at: RefCell::default(),
            probing: RefCell::default(),
            ledger: TokenLedger::at(host.store.clone(), move || sources(&recording, &home), now),
            scan_run: RefCell::default(),
            scanned_at: RefCell::default(),
            scan_error: RefCell::default(),
            activity: RefCell::default(),
            pending: RefCell::new(Deferred::resolved(())),
            closed: Cell::default(),
        });
        let own = module.clone();
        host.handle::<intents::UsageRefresh>(async move |args| {
            own.refresh(args.force == Some(true));
            Ok(())
        })?;
        let own = module.clone();
        host.handle::<intents::UsageTokens>(async move |args| own.tokens(args.range))?;
        Ok(module)
    }

    pub fn settled(&self) -> LocalFuture<()> {
        boxed(self.pending.borrow().clone().wait())
    }

    fn plan_agents(&self) -> Vec<Rc<dyn AgentDefinition>> {
        let Some(settings) = self.host.upgrade().map(|host| host.settings()) else { return Vec::new() };
        let asked = |definition: &Rc<dyn AgentDefinition>| {
            definition.usage().is_some_and(|usage| usage.plan()) && !agent_executable_setting(&settings, definition.kind()).is_empty()
        };
        self.agents.all().into_iter().filter(asked).collect()
    }

    fn publish(&self) {
        let Some(host) = self.host.upgrade().filter(|_| !self.closed.get()) else { return };
        let shown = self.plan_agents();
        let plans = shown.iter().filter_map(|definition| self.plans.borrow().get(&definition.kind()).cloned()).collect();
        host.publish_topic::<topics::Usage>(&UsageStateValue {
            plans,
            scanning: self.scan_run.borrow().is_some(),
            scanned_at: self.scanned_at.borrow().clone(),
            scan_error: self.scan_error.borrow().clone(),
            activity: self.activity.borrow().clone(),
        });
    }

    fn refresh(self: &Rc<Self>, force: bool) {
        if self.closed.get() {
            return;
        }
        let mut work: Vec<Deferred<()>> = self.plan_agents().into_iter().map(|definition| self.probe(definition, force)).collect();
        work.push(self.scan());
        self.activity.replace(self.read_activity());
        self.publish();
        self.pending.replace(rt::start(async move { _ = join_all(work.iter().map(Deferred::wait)).await }));
    }

    fn read_activity(&self) -> Option<UsageActivityValue> {
        let host = self.host.upgrade()?;
        let now = (self.now)();
        let stats = activity_stats(&PromptHistory::at(&host.home).activity(now - ACTIVITY_DAYS * DAY_MS), now);
        Some(UsageActivityValue { heatmap: stats.heatmap, rows: stats.rows })
    }

    fn probe(self: &Rc<Self>, definition: Rc<dyn AgentDefinition>, force: bool) -> Deferred<()> {
        let kind = definition.kind();
        if let Some(running) = self.probing.borrow().get(&kind) {
            return running.clone();
        }
        let previous = self.plans.borrow().get(&kind).cloned();
        let ready = previous.as_ref().is_some_and(|plan| plan.state == UsagePlanState::Ready);
        let fresh = self.plan_at.borrow().get(&kind).is_some_and(|at| (self.now)() - at < PLAN_FRESH_MS);
        if !force && ready && fresh {
            return Deferred::resolved(());
        }
        let kept = UsagePlanValue {
            agent: kind.as_str().to_owned(),
            label: definition.label(),
            state: UsagePlanState::Loading,
            subscription: previous.as_ref().and_then(|plan| plan.subscription.clone()),
            meters: previous.as_ref().map(|plan| plan.meters.clone()).unwrap_or_default(),
            note: None,
            fetched_at: previous.and_then(|plan| plan.fetched_at),
        };
        self.plans.borrow_mut().insert(kind, kept.clone());
        let asked = self.ask(definition);
        let own = self.clone();
        let run = rt::start(async move {
            let answer = rt::caught(asked).await.flatten();
            if let Ok(Some(_)) = &answer {
                own.plan_at.borrow_mut().insert(kind, (own.now)());
            }
            let value = match answer {
                Ok(Some(plan)) => UsagePlanValue {
                    state: UsagePlanState::Ready,
                    subscription: subscription_label(plan.subscription.as_deref()),
                    meters: plan_meters(&plan),
                    fetched_at: Some(time::iso(plan.fetched_at)),
                    note: plan.note,
                    ..kept
                },
                Ok(None) => UsagePlanValue { state: UsagePlanState::Failed, note: Some(executable_missing()), ..kept },
                Err(error) => {
                    let note = t!("Couldn't get plan limits · {error}", error = error.message());
                    UsagePlanValue { state: UsagePlanState::Failed, note: Some(note), ..kept }
                }
            };
            own.plans.borrow_mut().insert(kind, value);
            own.probing.borrow_mut().remove(&kind);
            own.publish();
        });
        self.probing.borrow_mut().insert(kind, run.clone());
        run
    }

    fn ask(self: &Rc<Self>, definition: Rc<dyn AgentDefinition>) -> LocalFuture<Result<Option<PlanUsage>>> {
        if let Some(probe) = &self.probe_plan {
            return probe(definition);
        }
        let environment = self.shell.environment();
        let host = self.host.clone();
        boxed(async move {
            let environment = environment.await;
            let Some(settings) = host.upgrade().map(|host| host.settings()) else { return Ok(None) };
            let path = environment.get("PATH").map(String::as_str);
            let Some(executable) = resolve_executable(agent_executable_setting(&settings, definition.kind()), path) else { return Ok(None) };
            let spec = BareSpec { cwd: support_directory(), env: environment, executable };
            probe_plan_usage(BareInput { definition, spec, connection: None, timeout_ms: None }).await.map(Some)
        })
    }

    fn scan(self: &Rc<Self>) -> Deferred<()> {
        if let Some(running) = self.scan_run.borrow().as_ref() {
            return running.clone();
        }
        let scan = self.ledger.scan();
        let own = self.clone();
        let run = rt::start(async move {
            own.scan_error.replace(match scan.wait().await {
                Ok(scan) => scan_error(&scan),
                Err(error) => Some(error.message().to_owned()),
            });
            own.scan_run.take();
            own.scanned_at.replace(Some(time::iso((own.now)())));
            own.publish();
        });
        self.scan_run.replace(Some(run.clone()));
        run
    }

    fn tokens(&self, range: UsageRange) -> Result<UsageTokensValue> {
        let labels: HashMap<String, String> = self.agents.all().iter().map(|definition| (definition.kind().as_str().to_owned(), definition.label())).collect();
        let home = self.host.upgrade().map(|host| host.home.clone()).unwrap_or_default();
        Ok(token_summary(&TokenSummaryInput {
            buckets: &self.ledger.buckets()?,
            range,
            now: (self.now)(),
            home: &home,
            agent_label: &|agent| labels.get(agent).cloned().unwrap_or_else(|| agent.to_owned()),
        }))
    }
}

impl AppModule for UsageModule {
    fn name(&self) -> &str {
        USAGE_MODULE
    }

    fn assembled(self: Rc<Self>, _services: Rc<BaseServices>) -> LocalFuture<Result<()>> {
        self.shell.invalidate();
        self.publish();
        ready(Ok(()))
    }

    fn reload(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.publish();
        ready(Ok(()))
    }

    fn shutdown(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.closed.set(true);
        ready(Ok(()))
    }
}
