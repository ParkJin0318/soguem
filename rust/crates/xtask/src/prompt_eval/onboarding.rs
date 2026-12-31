use std::cell::{Cell, RefCell};
use std::rc::Rc;

use agent_drivers::{SessionEvent, SessionUpdate, ToolStatus};
use indexmap::{IndexMap, IndexSet};
use jskit::regex::{Regex, RegexExt};
use jskit::rt::{LocalFuture, ready, sleep};
use jskit::{Result, Value, err, json, num, re, text, time, value};
use shared_content::genui::a2ui::{A2UIComponent, A2UISurface, bound_path, write_pointer};
use shared_protocol::{
    IntegrationSettings, OnboardingChatActionArgs, OnboardingChatItem, OnboardingChatStatus, OnboardingChatValue, OnboardingChecklistState,
    OnboardingSurfaceState, SettingsCheckItem, SettingsSuggestArgs, SettingsSuggestValue,
};
use shared_session::AgentKind;
use soguem_server::onboarding::chat::{ConnectionFactory, ONBOARDING_MODEL, OnboardingChat, OnboardingChatInit, OnboardingLaunch, OnboardingLaunchOutcome};
use soguem_server::onboarding::checklist::{DirectoryCheck, draft_checklist};
use soguem_server::onboarding::draft::{DraftSuggestions, OnboardingDraft};
use soguem_server::onboarding::scan::{OnboardingScan, ScannedPart};

use super::report::Metrics;
use super::summary::minutes_since;
use crate::agent_checks::which;

const LAYOUT: [&str; 7] = ["Column", "Row", "Card", "Divider", "Text", "Icon", "Button"];
const FIELDS: [&str; 2] = ["PathField", "SecretField"];
const STEPS: usize = 14;
const SETTLE_MS: i64 = 180_000;

#[derive(Clone)]
pub struct Persona {
    pub name: &'static str,
    pub work: &'static Regex,
    pub expected: &'static [&'static str],
    pub scan: OnboardingScan,
    pub says: Option<&'static str>,
    pub values: &'static [(&'static str, &'static str)],
}

fn part(label: &str, ok: bool, detail: &str) -> ScannedPart {
    ScannedPart { label: label.to_owned(), ok, detail: detail.to_owned() }
}

fn scan(claude: &str, soguem_repo: &str, rest: Vec<ScannedPart>) -> OnboardingScan {
    let machine = std::iter::once(part("claude 실행 파일", true, claude)).chain(rest).collect();
    OnboardingScan { claude: Some(claude.to_owned()), agy: None, soguem_repo: soguem_repo.to_owned(), machine }
}

fn no_transcription() -> ScannedPart {
    part("전사 환경", false, "없습니다. 없으면 녹음만 남습니다.")
}

fn dev_scan(more: Vec<ScannedPart>) -> OnboardingScan {
    let parts = [part("Android SDK", true, "/Users/dev/Library/Android/sdk"), no_transcription()];
    scan("/Users/dev/.local/bin/claude", "/Users/dev/code/soguem", parts.into_iter().chain(more).collect())
}

fn pm_scan() -> OnboardingScan {
    scan("/Users/pm/.local/bin/claude", "", vec![no_transcription(), part("vault 폴더", false, "/Users/pm/notes 가 없습니다.")])
}

fn design_scan() -> OnboardingScan {
    scan("/Users/designer/.local/bin/claude", "/Users/designer/code/soguem", vec![no_transcription()])
}

pub fn persona(name: &str) -> Option<Persona> {
    Some(match name {
        "onboard-dev" => Persona {
            name: "안드로이드 개발자",
            work: re!("코드|개발|구현"),
            expected: &["sessions", "git"],
            scan: dev_scan(Vec::new()),
            says: None,
            values: &[],
        },
        "onboard-pm" => Persona {
            name: "회의·문서 위주",
            work: re!("회의|미팅|문서|지식|일정"),
            expected: &["meetings", "wiki"],
            scan: pm_scan(),
            says: None,
            values: &[("vaultPath", "/Users/pm/Documents/notes")],
        },
        "onboard-default" => Persona {
            name: "기본으로",
            work: re!("코드|개발"),
            expected: &["sessions"],
            scan: dev_scan(Vec::new()),
            says: Some("잘 모르겠어요. 기본으로 해 주세요."),
            values: &[],
        },
        "onboard-full" => Persona {
            name: "다 써 보려는 개발자",
            work: re!("."),
            expected: &["sessions", "git", "meetings", "wiki", "calendar"],
            scan: dev_scan(vec![part("vault 폴더", false, "/Users/dev/code/soguem/llm-wiki 가 없습니다.")]),
            says: None,
            values: &[
                ("vaultPath", "/Users/dev/notes"),
                ("calendarICSURL", "https://calendar.google.com/calendar/ical/dev%40acme.com/private-0123456789abcdef/basic.ics"),
            ],
        },
        "onboard-designer" => {
            Persona {
                name: "디자이너", work: re!("디자인|기획|회의|미팅|시안"), expected: &["meetings", "wiki"], scan: design_scan(), says: None, values: &[]
            }
        }
        _ => return None,
    })
}

fn prop<'a>(component: &'a A2UIComponent, name: &str) -> Option<&'a str> {
    component.prop(name).and_then(Value::as_str)
}

fn picks(component: &A2UIComponent, persona: &Persona) -> Value {
    let option = |option: &Value| Some((option.get("value")?.as_str()?.to_owned(), option.get("label")?.as_str()?.to_owned()));
    let options: Vec<(String, String)> = component.prop("options").and_then(Value::as_array).into_iter().flatten().filter_map(option).collect();
    let mut picked: Vec<&String> = options.iter().filter(|(_, label)| persona.work.test(label)).map(|(value, _)| value).collect();
    if picked.is_empty() {
        picked.extend(options.first().map(|(value, _)| value));
    }
    if prop(component, "selection") == Some("single") {
        return value!(picked.first().map_or("", |value| value.as_str()));
    }
    if picked.is_empty() { value!([""]) } else { value!(picked) }
}

pub fn answer(surface: &A2UISurface, persona: &Persona) -> Value {
    let mut data = surface.data_model.clone();
    for component in surface.components.values() {
        let Some(path) = bound_path(component) else { continue };
        if component.component == "ChoicePicker" {
            data = write_pointer(&data, path, Some(picks(component, persona)));
        }
        let field = prop(component, "field").unwrap_or_default();
        if let Some((_, given)) = persona.values.iter().find(|(name, _)| *name == field) {
            data = write_pointer(&data, path, Some(value!(given)));
        }
    }
    data
}

pub fn present(persona: &Persona, path: &str) -> bool {
    let missing = format!("{path} ");
    !persona.scan.machine.iter().any(|item| !item.ok && item.detail.starts_with(&missing))
}

pub fn pressable(surface: &A2UISurface) -> Option<&str> {
    let buttons = || surface.components.values().filter(|component| component.component == "Button");
    buttons().find(|button| prop(button, "variant") == Some("primary")).or_else(|| buttons().next()).map(|button| button.id.as_str())
}

async fn settle(chat: &OnboardingChat) -> OnboardingChatValue {
    let started = time::now_ms();
    loop {
        let value = chat.value();
        let settled = matches!(value.status, OnboardingChatStatus::Waiting | OnboardingChatStatus::Failed);
        if settled || time::now_ms() - started > SETTLE_MS {
            return value;
        }
        sleep(200).await;
    }
}

struct NoSuggestions;

impl DraftSuggestions for NoSuggestions {
    fn suggest(&self, _args: SettingsSuggestArgs) -> LocalFuture<Result<SettingsSuggestValue>> {
        ready(Ok(SettingsSuggestValue::default()))
    }
}

#[derive(Default)]
struct Recording {
    updates: RefCell<Vec<SessionUpdate>>,
    turns: Cell<usize>,
}

impl Recording {
    fn note(&self, event: &SessionEvent) {
        match event {
            SessionEvent::Update { update } => self.updates.borrow_mut().push(update.clone()),
            SessionEvent::TurnEnded { .. } => self.turns.set(self.turns.get() + 1),
            _ => {}
        }
    }

    fn rejected(&self) -> Vec<String> {
        let failed = |update: &SessionUpdate| match update {
            SessionUpdate::ToolCall { update, .. } if update.status == Some(ToolStatus::Failed) => {
                Some(update.text.clone().unwrap_or_else(|| json::stringify(update.raw_output.as_ref().unwrap_or(&value!("")))))
            }
            _ => None,
        };
        self.updates.borrow().iter().filter_map(failed).collect()
    }

    fn cost(&self) -> f64 {
        let cost = |update: &SessionUpdate| match update {
            SessionUpdate::Usage { cost: Some(cost), .. } => Some(cost.amount.0),
            _ => None,
        };
        self.updates.borrow().iter().rev().find_map(cost).unwrap_or(0.0)
    }
}

#[derive(Debug)]
struct Walk {
    started: i64,
    first_surface_at: Option<i64>,
    text_only_turns: usize,
    asked_filled: usize,
    gaps_at_start: i64,
}

fn asked_filled(surface: &A2UISurface, settings: &IntegrationSettings) -> usize {
    let settings = json::to_value(settings);
    let filled = |component: &&A2UIComponent| {
        let Some(field) = prop(component, "field").filter(|_| component.component != "SecretField") else { return false };
        let current = settings.get(field).and_then(Value::as_str).unwrap_or_default();
        !text::trim(current).is_empty() && (field != "claudeExecutable" || current.starts_with('/'))
    };
    surface.components.values().filter(filled).count()
}

fn has(surface: &A2UISurface, name: &str) -> bool {
    surface.components.values().any(|component| component.component == name)
}

fn open_surface(value: &OnboardingChatValue) -> Option<&A2UISurface> {
    value.items.iter().rev().find_map(|item| match item {
        OnboardingChatItem::Surface { surface, state: OnboardingSurfaceState::Open, .. } => Some(surface),
        _ => None,
    })
}

async fn walk(chat: &OnboardingChat, draft: &OnboardingDraft, persona: &Persona, exists: &DirectoryCheck) -> Result<Walk> {
    let mut walk = Walk { started: time::now_ms(), first_surface_at: None, text_only_turns: 0, asked_filled: 0, gaps_at_start: -1 };
    let mut says = persona.says;
    chat.check_availability().await?;
    chat.start().wait().await?;
    for step in 0..STEPS {
        let value = settle(chat).await;
        if value.status != OnboardingChatStatus::Waiting {
            break;
        }
        let Some(surface) = open_surface(&value) else {
            walk.text_only_turns += 1;
            chat.send("화면으로 보여 주십시오.")?;
            continue;
        };
        walk.first_surface_at.get_or_insert_with(time::now_ms);
        if has(surface, "StartCard") {
            let rows = draft_checklist(&draft.draft(), Some(exists));
            walk.gaps_at_start = rows.iter().filter(|row| row.state == OnboardingChecklistState::Empty).count() as i64;
            break;
        }
        walk.asked_filled += asked_filled(surface, &draft.draft());
        if let Some(says) = says.take_if(|_| step > 0) {
            chat.send(says)?;
            continue;
        }
        let Some(button) = pressable(surface) else {
            chat.send("다음으로 가 주십시오.")?;
            continue;
        };
        let pressed =
            OnboardingChatActionArgs { surface_id: surface.surface_id.clone(), component_id: button.to_owned(), data_model: answer(surface, persona) };
        chat.action(&pressed)?;
    }
    Ok(walk)
}

pub fn flow(surface: &A2UISurface) -> String {
    let named = surface.components.values().map(|component| component.component.as_str());
    let domain = named.filter(|name| !LAYOUT.contains(name) && !FIELDS.contains(name)).map(str::to_owned);
    let field = |component: &A2UIComponent| prop(component, "field").map(|field| format!("{}:{field}", component.component));
    let shown: IndexSet<String> = domain.chain(surface.components.values().filter_map(field)).collect();
    if shown.is_empty() { "글".to_owned() } else { shown.into_iter().collect::<Vec<_>>().join("+") }
}

fn hundredths(value: f64) -> f64 {
    num::round(value * 100.0) / 100.0
}

fn metrics(persona: &Persona, last: &OnboardingChatValue, walk: &Walk, settings: &IntegrationSettings, recording: &Recording) -> Metrics {
    let surfaces: Vec<&A2UISurface> = last
        .items
        .iter()
        .filter_map(|item| match item {
            OnboardingChatItem::Surface { surface, .. } => Some(surface),
            _ => None,
        })
        .collect();
    let (rejected, chosen) = (recording.rejected(), &settings.modules);
    let expected = |id: &String| persona.expected.contains(&id.as_str());
    let recalled = persona.expected.iter().filter(|id| chosen.iter().any(|module| module == *id)).count();
    let values = [
        format!("vault={}", if settings.vault_path.is_empty() { "-" } else { &settings.vault_path }),
        format!("ics={}", if text::trim(&settings.calendar_ics_url).is_empty() { "-" } else { "적음" }),
        format!("theme={}", settings.theme.mode),
    ];
    let first_seconds = walk.first_surface_at.map_or(-1.0, |at| num::round((at - walk.started) as f64 / 1000.0));
    let one_line = |text: &String| text::slice(&re!(r"\s+").replace_with(text, |_| " ".to_owned()), 0, 160).to_owned();
    let metrics = [
        ("persona", value!(persona.name)),
        ("endedAs", value!(last.status)),
        ("flow", value!(surfaces.iter().map(|surface| flow(surface)).collect::<Vec<_>>().join(" > "))),
        ("surfaces", value!(surfaces.len())),
        ("renderRejections", value!(rejected.len())),
        ("rejected", value!(rejected.iter().map(one_line).collect::<Vec<_>>().join(" | "))),
        ("firstAskedWork", value!(surfaces.first().is_some_and(|first| has(first, "ChoicePicker") && !has(first, "ModulePicker")))),
        ("reachedStart", value!(surfaces.iter().any(|surface| has(surface, "StartCard")))),
        ("modules", value!(chosen.join(" "))),
        ("values", value!(values.join(" "))),
        ("gapsAtStart", value!(walk.gaps_at_start)),
        ("modulesRecall", value!(hundredths(recalled as f64 / persona.expected.len() as f64))),
        ("extraModules", value!(chosen.iter().filter(|id| !expected(id)).count())),
        ("askedFilled", value!(walk.asked_filled)),
        ("textOnlyTurns", value!(walk.text_only_turns)),
        ("firstSurfaceSeconds", value!(first_seconds)),
        ("minutes", minutes_since(walk.started)),
        ("turns", value!(recording.turns.get())),
        ("costUSD", value!(num::round(recording.cost() * 1000.0) / 1000.0)),
    ];
    metrics.into_iter().map(|(name, metric)| (name.to_owned(), metric)).collect()
}

pub struct OnboardingRun {
    pub persona: Persona,
    pub model: Option<String>,
    pub agent: AgentKind,
    pub executable: String,
    pub shim: String,
    pub connection: Option<ConnectionFactory>,
}

impl OnboardingRun {
    pub async fn measure(self) -> Result<Metrics> {
        let OnboardingRun { persona, model, agent, executable, shim, connection } = self;
        let recording = Rc::new(Recording::default());
        let detected = IntegrationSettings {
            soguem_repo_path: persona.scan.soguem_repo.clone(),
            claude_executable: persona.scan.claude.clone().unwrap_or_else(|| "claude".to_owned()),
            ..Default::default()
        };
        let judged = persona.clone();
        let exists: DirectoryCheck = Rc::new(move |path| present(&judged, path));
        let draft = OnboardingDraft::new(detected, Rc::new(NoSuggestions), |_| {}, Some(exists.clone()));
        let missing = |item: &ScannedPart| SettingsCheckItem {
            modules: Vec::new(),
            label: item.label.clone(),
            ok: item.ok,
            detail: item.detail.clone(),
            setup: None,
            command: None,
            field: None,
        };
        let gaps: Vec<SettingsCheckItem> = persona.scan.machine.iter().filter(|item| !item.ok).map(missing).collect();
        let launch = OnboardingLaunch { executable, environment: IndexMap::from([("SOGUEM_CLI_BIN".to_owned(), shim)]) };
        let (scanned, noted) = (persona.scan.clone(), recording.clone());
        let chat = OnboardingChat::new(OnboardingChatInit {
            draft: draft.clone(),
            scan: Rc::new(move || ready(Ok(scanned.clone()))),
            readiness: Rc::new(move || gaps.clone()),
            launch: Rc::new(move |_| ready(Ok(OnboardingLaunchOutcome::Launch(launch.clone())))),
            publish: Rc::new(|_| {}),
            emit: Rc::new(|_| {}),
            connection,
            agent: Some(agent),
            observe: Some(Rc::new(move |event| noted.note(event))),
            model: Some(model.unwrap_or_else(|| ONBOARDING_MODEL.to_owned())),
            now: None,
        });
        let walked = walk(&chat, &draft, &persona, &exists).await;
        let last = chat.value();
        chat.shutdown();
        Ok(metrics(&persona, &last, &walked?, &draft.draft(), &recording))
    }
}

pub async fn onboarding_scenario(name: &str, model: Option<String>, agent: Option<AgentKind>, shim: &str) -> Result<Metrics> {
    let persona = persona(name).ok_or_else(|| err!("모르는 온보딩 시나리오: {name}"))?;
    let agent = agent.unwrap_or(AgentKind::Claude);
    let executable = which(agent.as_str()).ok_or_else(|| err!("{agent} 를 찾지 못했습니다"))?;
    OnboardingRun { persona, model, agent, executable, shim: shim.to_owned(), connection: None }.measure().await
}
