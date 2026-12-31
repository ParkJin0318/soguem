use std::rc::Rc;

use agent_drivers::{prompt_asset, render_prompt};
use indexmap::{IndexMap, IndexSet};
use jskit::rt::{self, LocalFuture};
use jskit::{Result, text};
use server_data::{ProcessRunOptions, ProcessRunning, ShellProcessRunner, process_alive};
use server_host::{AppHost, AppModule, BaseServices};
use server_session::{AutoAllowWhen, SessionContribution, SessionEngine, SessionExtension, SessionExtensionContext};
use shared_protocol::intents;

use crate::binary::{desktop_binary, desktop_state_root};
use crate::center::{AttachOptions, DesktopCenter, DesktopCenterInit, ExecutableOf};
use crate::cli::{DesktopCli, DesktopCliInit, DesktopRunning};
use crate::gate::desktop_gate;
use crate::tools::{DESKTOP_MCP_SERVER, desktop_auto_allowed, desktop_mcp_server};

pub const DESKTOP_MODULE: &str = "desktop";
const DESKTOP_TEXT: &str = include_str!("../prompts/desktop.md");

#[derive(Clone, Default)]
pub struct DesktopSeams {
    pub cli: Option<Rc<dyn DesktopRunning>>,
    pub executable_of: Option<ExecutableOf>,
    pub alive: Option<Rc<dyn Fn(i64) -> bool>>,
}

pub struct DesktopExtension {
    center: Rc<DesktopCenter>,
    available: Rc<dyn Fn() -> bool>,
    prompt: String,
}

impl DesktopExtension {
    pub fn new(center: Rc<DesktopCenter>, available: Rc<dyn Fn() -> bool>) -> Result<Rc<Self>> {
        let prompt = render_prompt(&prompt_asset("desktop", DESKTOP_TEXT)?, &[])?;
        Ok(Rc::new(Self { center, available, prompt }))
    }
}

impl SessionExtension for DesktopExtension {
    fn name(&self) -> &str {
        DESKTOP_MODULE
    }

    fn contribute(&self, context: &SessionExtensionContext) -> SessionContribution {
        let Some(session_id) = context.session_id.clone().filter(|_| (self.available)()) else { return SessionContribution::default() };
        let roots: Vec<String> = context.cwd.iter().chain(&context.worktree_of).cloned().collect();
        self.center.track(&session_id, &roots);
        let center = self.center.clone();
        let own = session_id.clone();
        let allowed: AutoAllowWhen = Rc::new(move |name, input| desktop_auto_allowed(&own, &center, name, input));
        SessionContribution {
            mcp_servers: IndexMap::from([(DESKTOP_MCP_SERVER.to_owned(), desktop_mcp_server(&session_id, &self.center))]),
            gates: vec![desktop_gate(&session_id, &self.center)],
            auto_allow_when: Some(allowed),
            system_prompt: Some(self.prompt.clone()),
            ..SessionContribution::default()
        }
    }

    fn retain(&self, ids: &IndexSet<String>) {
        self.center.retain(ids);
    }
}

struct DesktopModule {
    center: Rc<DesktopCenter>,
    engine: Rc<SessionEngine>,
    available: Rc<dyn Fn() -> bool>,
}

impl AppModule for DesktopModule {
    fn name(&self) -> &str {
        DESKTOP_MODULE
    }

    fn bootstrapped(self: Rc<Self>) -> LocalFuture<Result<()>> {
        let center = self.center.clone();
        rt::spawn(async move {
            let _ = center.sweep().await;
            center.refresh_status().await;
        });
        rt::ready(Ok(()))
    }

    fn assembled(self: Rc<Self>, _services: Rc<BaseServices>) -> LocalFuture<Result<()>> {
        let extension = match DesktopExtension::new(self.center.clone(), self.available.clone()) {
            Ok(extension) => extension,
            Err(error) => return rt::ready(Err(error)),
        };
        self.engine.extend(extension);
        let center = self.center.clone();
        rt::spawn(async move {
            center.refresh_status().await;
        });
        rt::ready(Ok(()))
    }

    fn shutdown(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.engine.unextend(DESKTOP_MODULE);
        let closing = self.center.close();
        rt::boxed(async move {
            closing.await;
            Ok(())
        })
    }
}

async fn executable_of(pid: i64) -> Result<Option<String>> {
    let options = ProcessRunOptions { timeout: Some(10.0), ..ProcessRunOptions::default() };
    let result = ShellProcessRunner.run("/bin/ps", &["-o", "comm=", "-p", &pid.to_string()], options).await?;
    let path = text::trim(&result.stdout);
    Ok((result.exit_code == 0 && !path.is_empty()).then(|| path.to_owned()))
}

fn installed(data_directory: Option<&str>) -> Rc<dyn Fn() -> Option<String>> {
    let data = data_directory.map(str::to_owned);
    Rc::new(move || desktop_binary(data.as_deref()?))
}

pub fn desktop_center(host: &Rc<AppHost>, seams: DesktopSeams) -> Rc<DesktopCenter> {
    let data = host.data_directory.as_deref();
    let (publisher, emitter) = (Rc::downgrade(host), Rc::downgrade(host));
    DesktopCenter::new(DesktopCenterInit {
        cli: seams.cli.unwrap_or_else(|| {
            DesktopCli::new(DesktopCliInit {
                binary: installed(data),
                home: data.map(desktop_state_root).unwrap_or_default(),
                runner: Rc::new(ShellProcessRunner),
            })
        }),
        publish: Rc::new(move |topic, value| {
            if let Some(host) = publisher.upgrade() {
                host.publish(topic, value);
            }
        }),
        emit: Rc::new(move |topic, value| {
            if let Some(host) = emitter.upgrade() {
                host.emit(topic, value);
            }
        }),
        executable_of: seams.executable_of.unwrap_or_else(|| Rc::new(|pid| rt::boxed(executable_of(pid)))),
        alive: seams.alive.unwrap_or_else(|| Rc::new(process_alive)),
        now: None,
    })
}

pub fn desktop_intents(host: &Rc<AppHost>, center: &Rc<DesktopCenter>) -> Result<()> {
    let own = center.clone();
    host.handle::<intents::DesktopRefresh>(async move |_| Ok(own.refresh_status().await))?;
    let own = center.clone();
    host.handle::<intents::DesktopApps>(async move |args| own.choices(&args.id).await)?;
    let own = center.clone();
    host.handle::<intents::DesktopAttach>(async move |args| {
        let center = own.clone();
        let work = rt::start(async move {
            center.attach(&args.id, &args.app, AttachOptions::default()).await?;
            Ok(center.session(&args.id))
        });
        work.wait().await
    })?;
    let own = center.clone();
    host.handle::<intents::DesktopDetach>(async move |args| {
        own.detach(&args.id, Some(&args.app));
        Ok(())
    })?;
    let own = center.clone();
    host.handle::<intents::DesktopCursor>(async move |args| {
        let center = own.clone();
        rt::start(async move { center.set_cursor(&args.id, args.on).await }).wait().await
    })
}

pub fn install(host: &Rc<AppHost>, engine: &Rc<SessionEngine>, seams: DesktopSeams) -> Result<Rc<dyn AppModule>> {
    let binary = installed(host.data_directory.as_deref());
    let scripted = seams.cli.is_some();
    let center = desktop_center(host, seams);
    desktop_intents(host, &center)?;
    Ok(Rc::new(DesktopModule { center, engine: engine.clone(), available: Rc::new(move || scripted || binary().is_some()) }))
}
