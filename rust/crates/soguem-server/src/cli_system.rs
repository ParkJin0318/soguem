use std::rc::Rc;
use std::sync::OnceLock;

use jskit::rt::{self, LocalFuture, boxed};
use jskit::{Result, time};
use server_data::sys::{exists, join};
use server_data::{ProcessRunOptions, ProcessRunning, ShellProcessRunner, server_label, succeeded, support_directory};
use server_host::{AppHost, AppModule, Gateway, NamedModule, confirm_or_preview, gateway_on};
use shared_base::to_iso;
use shared_protocol::{NoArgs, WtError};
use soguem_tools::{SYSTEM_OPERATIONS as OPS, ServerConfirmArgs, ServerLeaving, ServerStatus};
use zodlite::{Schema, boolean, object, shape};

use crate::service::{launch_agents_directory, running_build, user_id};

pub const CLI_SYSTEM_MODULE: &str = "cliSystem";

const LEAVE_DELAY_MS: u64 = 100;

#[derive(Clone)]
pub struct CliSystemSeams {
    pub loaded: Rc<dyn Fn(&str) -> LocalFuture<Result<bool>>>,
    pub stop: Rc<dyn Fn()>,
    pub restart: Rc<dyn Fn(&Rc<AppHost>) -> bool>,
    pub launch_agents: String,
    pub uid: u32,
    pub build: Rc<dyn Fn() -> Option<String>>,
    pub started_at: String,
}

pub fn process_started() -> i64 {
    static STARTED: OnceLock<i64> = OnceLock::new();
    *STARTED.get_or_init(time::now_ms)
}

impl CliSystemSeams {
    pub fn real() -> Self {
        CliSystemSeams {
            loaded: Rc::new(|domain| {
                let options = ProcessRunOptions { timeout: Some(10.0), ..ProcessRunOptions::default() };
                let run = ShellProcessRunner.run("/bin/launchctl", &["print", domain], options);
                boxed(async move { Ok(succeeded(&run.await?)) })
            }),
            stop: Rc::new(|| {
                rt::set_timeout(LEAVE_DELAY_MS, || _ = unsafe { libc::raise(libc::SIGTERM) });
            }),
            restart: Rc::new(|host| host.restart()),
            launch_agents: launch_agents_directory(),
            uid: user_id(),
            build: Rc::new(running_build),
            started_at: to_iso(process_started()),
        }
    }
}

fn confirm_schema() -> Schema {
    object(shape! { "confirm": boolean().optional() })
}

fn leaving() -> ServerLeaving {
    ServerLeaving { label: server_label(None), pid: i64::from(std::process::id()) }
}

pub fn cli_system_operations(gateway: &Gateway, host: &Rc<AppHost>, seams: CliSystemSeams) -> Result<()> {
    let (own, status) = (Rc::downgrade(host), seams.clone());
    gateway.op(OPS.server_status, object(shape! {}), async move |_: NoArgs, _| {
        let home = support_directory();
        let label = server_label(Some(&home));
        let build = (status.build)();
        let installed = exists(&join(&[&status.launch_agents, &format!("{label}.plist")]));
        let loaded = (status.loaded)(&format!("gui/{}/{label}", status.uid)).await?;
        Ok(ServerStatus {
            label,
            installed,
            loaded,
            home,
            reachable: true,
            pid: Some(i64::from(std::process::id())),
            attended: own.upgrade().map(|host| host.clients.attended() as i64),
            started_at: Some(status.started_at.clone()),
            build,
        })
    })?;

    let stop = seams.stop.clone();
    gateway.op(OPS.server_stop, confirm_schema(), async move |args: ServerConfirmArgs, _| {
        let leaving = leaving();
        confirm_or_preview(args.confirm, "서버 내리기 — 도는 세션·녹음 정리가 끊긴다", Some(&leaving.label))?;
        stop();
        Ok(leaving)
    })?;

    let own = Rc::downgrade(host);
    gateway.op(OPS.server_restart, confirm_schema(), async move |args: ServerConfirmArgs, _| {
        let leaving = leaving();
        confirm_or_preview(args.confirm, "서버 다시 띄우기 — 도는 세션·녹음 정리가 끊긴다", Some(&leaving.label))?;
        if !own.upgrade().is_some_and(|host| (seams.restart)(&host)) {
            let hint = "launchd 가 띄운 서버가 아닙니다 — 띄운 쪽에서 내리고 다시 띄우세요.";
            return Err(WtError::new("이 서버는 스스로 다시 뜰 수 없습니다.", Some(hint)).into());
        }
        Ok(leaving)
    })
}

pub fn install(host: &Rc<AppHost>) -> Result<Rc<dyn AppModule>> {
    cli_system_operations(&gateway_on(host), host, CliSystemSeams::real())?;
    Ok(NamedModule::new(CLI_SYSTEM_MODULE))
}
