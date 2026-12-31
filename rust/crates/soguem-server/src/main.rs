use std::cell::{Cell, OnceCell};
use std::io::Write;
use std::process::exit;
use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jskit::{Result, json, rt, value};
use server_data::sys::{env, mkdir_all, system_error};
use server_data::{cli_endpoint_path, control_socket, describe_legacy_import, lock_path, open_database, process_env, support_directory};
use server_host::{AppHost, AppHostInit};
use shared_base::{SERVER_CATALOGS, TRANSLATED_LOCALES, error_message, load_catalogs, set_locale, t};
use shared_protocol::{DaemonEndpoint, SERVER_EXIT};
use soguem_server::app_update::{APP_UPDATE, AppUpdateModule};
use soguem_server::assembly::{assemble, default_settings};
use soguem_server::cli_endpoint::{remove_cli_endpoint, write_cli_endpoint};
use soguem_server::cli_system::process_started;
use soguem_server::control::{ControlServer, ControlServerOptions};
use soguem_server::lock::acquire_lock;
use soguem_server::modules::{InstallModulesOptions, install_modules};
use soguem_server::peer::{CodeSignaturePeer, peer_pid};
use soguem_server::server::{DaemonServer, DaemonServerOptions};
use soguem_server::service::{ServiceSeams, run_service_command, running_build};
use soguem_tools::AppEndpoint;
use tokio::signal::unix::{SignalKind, signal};

const RESTART_DELAY_MS: u64 = 100;
const SHUTDOWN_LIMIT_MS: u64 = 3_000;
const CLUSTER_STOP_LIMIT_MS: i64 = 5_000;
const OPEN_FILES: libc::rlim_t = 1 << 20;

fn raise_open_files() {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) == 0 && limit.rlim_cur < limit.rlim_max.min(OPEN_FILES) {
            limit.rlim_cur = limit.rlim_max.min(OPEN_FILES);
            libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
        }
    }
}

fn random_token() -> Result<String> {
    let mut bytes = [0u8; 32];
    if unsafe { libc::getentropy(bytes.as_mut_ptr().cast(), bytes.len()) } != 0 {
        return Err(system_error(&std::io::Error::last_os_error(), "getentropy", "").into());
    }
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn stop_on(kind: SignalKind, shutdown: &Rc<dyn Fn(i32)>) -> Result<()> {
    let (mut signals, shutdown) = (signal(kind)?, shutdown.clone());
    rt::spawn(async move {
        while signals.recv().await.is_some() {
            shutdown(SERVER_EXIT.stop);
        }
    });
    Ok(())
}

async fn serve() -> Result<()> {
    let home = support_directory();
    mkdir_all(&home)?;
    let Some(lock) = acquire_lock(&lock_path())?.map(Rc::new) else {
        jskit::console_error!("이 데이터 폴더의 서버가 이미 돌고 있습니다");
        exit(SERVER_EXIT.stop);
    };
    let database = match open_database(&home, &process_env()) {
        Ok(database) => database,
        Err(error) => {
            jskit::console_error!("데이터베이스를 열 수 없습니다: {}", error_message(error));
            lock.release();
            exit(SERVER_EXIT.config);
        }
    };
    let (store, cluster) = (database.store, database.cluster);
    if let Some(imported) = describe_legacy_import(&database.legacy) {
        jskit::console_error!("{imported}");
    }

    let token = match env("SOGUEM_CORE_TOKEN").filter(|token| !token.is_empty()) {
        Some(token) => token,
        None => random_token()?,
    };
    let cli_token = random_token()?;
    let server = DaemonServer::new(DaemonServerOptions { cli_token: Some(cli_token.clone()), ..DaemonServerOptions::new(&token) })?;
    load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS)?;

    let shutdown_slot: Rc<OnceCell<Rc<dyn Fn(i32)>>> = Rc::default();
    let slot = shutdown_slot.clone();
    let restart: Rc<dyn Fn()> = Rc::new(move || {
        let slot = slot.clone();
        rt::set_timeout(RESTART_DELAY_MS, move || {
            if let Some(shutdown) = slot.get() {
                shutdown(SERVER_EXIT.restart);
            }
        });
    });
    let dumped = cluster.clone();
    let host = AppHost::new(AppHostInit {
        backup: Some(Rc::new(move |target| dumped.dump_to(target))),
        data_directory: Some(home),
        default_settings: Rc::new(default_settings),
        restart: Some(restart.clone()),
        locale: Some(Rc::new(set_locale)),
        ..AppHostInit::new(server.clone(), store.clone(), assemble)
    })?;
    install_modules(&host, None, InstallModulesOptions { auto_setup: true })?;

    let (quitting, idle) = (host.clone(), host.clone());
    let port = server.port();
    let control = Rc::new(ControlServer::new(ControlServerOptions {
        path: control_socket(None),
        verifier: Rc::new(CodeSignaturePeer::new(env("SOGUEM_CLIENT_REQUIREMENT"))),
        clients: host.clients.clone(),
        endpoint: Rc::new(move || DaemonEndpoint { port, token: token.clone() }),
        build: running_build(),
        quitting: Rc::new(move |client, relaunch| {
            let host = quitting.clone();
            rt::boxed(async move {
                host.client_quitting().await;
                let handed = host.module::<AppUpdateModule>(APP_UPDATE).map(|update| update.hand_off(client.pid(), relaunch));
                if let Some(Err(error)) = handed {
                    jskit::console_error!("받아 둔 빌드를 넘기지 못했습니다: {}", error_message(error));
                }
                Ok(())
            })
        }),
        restart: Rc::new(move || {
            if !idle.idle() {
                return Some(t!("Recording is in progress, so the server won't restart now. It tries again after the recording ends."));
            }
            restart();
            None
        }),
        pid_of: Rc::new(peer_pid),
    }));

    let closing = Cell::new(false);
    let (ending, listening, answering) = (host.clone(), control.clone(), server.clone());
    let shutdown: Rc<dyn Fn(i32)> = Rc::new(move |code| {
        if closing.replace(true) {
            return;
        }
        let (host, control, server, store, cluster) = (ending.clone(), listening.clone(), answering.clone(), store.clone(), cluster.clone());
        let lock = lock.clone();
        rt::spawn(async move {
            let _ = rt::caught(rt::within(SHUTDOWN_LIMIT_MS, host.shutdown())).await;
            let steps: [Box<dyn FnOnce()>; 6] = [
                Box::new(|| remove_cli_endpoint(&cli_endpoint_path(), i64::from(std::process::id()))),
                Box::new(move || control.close()),
                Box::new(move || server.stop()),
                Box::new(move || store.close()),
                Box::new(move || {
                    cluster.stop_and_wait(Some(CLUSTER_STOP_LIMIT_MS));
                }),
                Box::new(move || lock.release()),
            ];
            for step in steps {
                let _ = rt::attempt(step);
            }
            exit(code);
        });
    });
    let _ = shutdown_slot.set(shutdown.clone());
    stop_on(SignalKind::terminate(), &shutdown)?;
    stop_on(SignalKind::interrupt(), &shutdown)?;

    let endpoint = AppEndpoint { port: port.into(), token: cli_token, pid: i64::from(std::process::id()) };
    if let Err(error) = write_cli_endpoint(&cli_endpoint_path(), &endpoint) {
        jskit::console_error!("CLI 접속 정보를 쓰지 못했습니다: {}", error_message(error));
    }
    if let Err(error) = control.listen() {
        jskit::console_error!("제어 소켓을 열지 못했습니다: {}", error_message(error));
    }
    jskit::console_log!("{}", json::stringify(&value!({ "port": port })));
    let _ = std::io::stdout().flush();

    host.bootstrap().ended().await;
    std::future::pending().await
}

fn main() {
    process_started();
    raise_open_files();
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("service") {
        let args: Vec<String> = args.collect();
        exit(rt::run(async move { run_service_command(&args, &support_directory(), &ServiceSeams::real()).await }));
    }
    if let Err(error) = rt::run(serve()) {
        jskit::console_error!("{}", error_message(error));
        exit(1);
    }
}
