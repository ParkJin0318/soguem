use std::cell::RefCell;
use std::rc::{Rc, Weak};

use agent_drivers::{AgentTerminalPacks, Agents, TerminalPackRow, TerminalPackState};
use jskit::rt::{LocalFuture, ready};
use jskit::{Result, Value, err};
use server_data::{
    PackLinkInput, SOGUEM_PACKS, live_support_directory, pack_link_status, skills_directory, support_directory, sync_pack_links, terminal_pack_folders,
};
use server_engine::server_agents;
use server_host::{AppHost, AppModule};
use shared_base::compare_code_units;
use soguem_tools::{APP_OPERATIONS, AppAgentPackRow, AppAgentPackState, AppAgentPacks, AppPackLinks};
use zodlite::{object, shape};

pub const TERMINAL_PACKS_MODULE: &str = "terminalPacks";

#[derive(Clone, Default)]
pub struct TerminalPacksOptions {
    pub skills_dir: Option<String>,
    pub automatic: Option<bool>,
    pub home: Option<String>,
    pub agents: Option<Rc<Agents>>,
}

fn agent_row(row: TerminalPackRow) -> AppAgentPackRow {
    let (state, label, detail) = match row.state {
        TerminalPackState::Linked => (AppAgentPackState::Linked, "실림", None),
        TerminalPackState::Missing => (AppAgentPackState::Missing, "없음", None),
        TerminalPackState::Stale => (AppAgentPackState::Stale, "다른 자리", Some("다른 자리의 팩을 가리킵니다. 맞추면 이 서버의 팩으로 바꿉니다.")),
        TerminalPackState::Blocked => (
            AppAgentPackState::Blocked,
            "막힘",
            Some("같은 이름의 플러그인 폴더가 있어 건드리지 않습니다. 그 에이전트의 명령으로 거둔 뒤(plugin uninstall) 다시 맞추면 실립니다."),
        ),
    };
    AppAgentPackRow { name: row.name, state, label: label.to_owned(), path: row.path, detail: detail.map(str::to_owned) }
}

fn count(names: &Option<Vec<String>>) -> usize {
    names.as_ref().map_or(0, Vec::len)
}

struct TerminalPacks {
    host: Weak<AppHost>,
    skills_dir: String,
    automatic: bool,
    home: String,
    agents: Rc<Agents>,
    known: Vec<String>,
    applied: RefCell<Option<PackLinkInput>>,
}

impl TerminalPacks {
    fn input(&self) -> Result<PackLinkInput> {
        let host = self.host.upgrade().ok_or_else(|| err!("서버가 닫혔습니다"))?;
        let mut off = host.settings().packs_off.clone();
        off.sort_by(|left, right| compare_code_units(left, right));
        Ok(PackLinkInput { skills_dir: self.skills_dir.clone(), packs_root: host.services().map(|services| services.packs_root.clone()), off })
    }

    fn rows(&self, packs: &dyn AgentTerminalPacks, wanted: &[String]) -> Result<Vec<AppAgentPackRow>> {
        Ok(packs.status(&self.home, wanted, &self.known)?.into_iter().map(agent_row).collect())
    }

    fn with_agents(&self, mut links: AppPackLinks, given: &PackLinkInput, apply: bool) -> Result<AppPackLinks> {
        let mut agents = Vec::new();
        for definition in self.agents.all() {
            let Some(packs) = definition.terminal().and_then(|terminal| terminal.packs()).filter(|packs| packs.present(&self.home)) else { continue };
            let wanted = terminal_pack_folders(given.packs_root.as_deref(), &given.off);
            let mut entry = AppAgentPacks { agent: definition.kind().to_string(), directory: packs.directory(&self.home), ..AppAgentPacks::default() };
            if !apply {
                entry.rows = self.rows(packs, &wanted)?;
            } else {
                match packs.sync(&self.home, &wanted, &self.known) {
                    Ok(result) => {
                        entry.rows = result.rows.into_iter().map(agent_row).collect();
                        (entry.created, entry.removed) = (Some(result.created), Some(result.removed));
                    }
                    Err(error) => {
                        entry.rows = self.rows(packs, &wanted)?;
                        (entry.created, entry.removed, entry.failed) = (Some(Vec::new()), Some(Vec::new()), Some(vec![error.to_string()]));
                    }
                }
            }
            agents.push(entry);
        }
        if !agents.is_empty() {
            links.agents = Some(agents);
        }
        Ok(links)
    }

    fn status(&self) -> Result<AppPackLinks> {
        let given = self.input()?;
        self.with_agents(pack_link_status(&given)?, &given, false)
    }

    fn sync(&self) -> Result<AppPackLinks> {
        let given = self.input()?;
        let result = self.with_agents(sync_pack_links(&given)?, &given, true)?;
        self.applied.replace(Some(given));
        let (created, removed) = (count(&result.created), count(&result.removed));
        if created + removed > 0 {
            jskit::console_log!("[packs] 터미널 팩 링크를 맞췄습니다 — 만듦 {created} · 지움 {removed}");
        }
        for failure in result.failed.iter().flatten() {
            jskit::console_error!("[packs] 터미널 팩 링크를 맞추지 못했습니다: {failure}");
        }
        for other in result.agents.iter().flatten() {
            let (created, removed) = (count(&other.created), count(&other.removed));
            if created + removed > 0 {
                jskit::console_log!("[packs] 터미널 {} 의 팩을 맞췄습니다 — 지음 {created} · 거둠 {removed}", other.agent);
            }
            for failure in other.failed.iter().flatten() {
                jskit::console_error!("[packs] 터미널 {} 의 팩을 맞추지 못했습니다: {failure}", other.agent);
            }
        }
        Ok(result)
    }

    fn settle(&self) -> Result<()> {
        if self.applied.borrow().as_ref() == Some(&self.input()?) {
            return Ok(());
        }
        self.sync().map(drop)
    }
}

impl AppModule for TerminalPacks {
    fn name(&self) -> &str {
        TERMINAL_PACKS_MODULE
    }

    fn reload(self: Rc<Self>) -> LocalFuture<Result<()>> {
        if self.automatic
            && let Err(error) = self.settle()
        {
            jskit::console_error!("[packs] 터미널 팩 링크를 맞추지 못했습니다: {error}");
        }
        ready(Ok(()))
    }
}

pub fn install(host: &Rc<AppHost>, options: TerminalPacksOptions) -> Result<Rc<dyn AppModule>> {
    let module = Rc::new(TerminalPacks {
        host: Rc::downgrade(host),
        skills_dir: options.skills_dir.unwrap_or_else(|| skills_directory(Some(&host.home))),
        automatic: options.automatic.unwrap_or_else(|| support_directory() == live_support_directory()),
        home: options.home.unwrap_or_else(|| host.home.clone()),
        agents: options.agents.unwrap_or_else(|| server_agents(None)),
        known: SOGUEM_PACKS.iter().map(|name| (*name).to_owned()).collect(),
        applied: RefCell::default(),
    });
    let (status, link) = (module.clone(), module.clone());
    host.cli(APP_OPERATIONS.packs_status, object(shape! {}).passthrough(), async move |_: Value, _| status.status())?;
    host.cli(APP_OPERATIONS.packs_link, object(shape! {}).passthrough(), async move |_: Value, _| link.sync())?;
    Ok(module)
}
