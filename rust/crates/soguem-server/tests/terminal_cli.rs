#[path = "support/place.rs"]
mod place;
mod support;

use std::os::unix::fs::symlink;
use std::rc::Rc;

use jskit::value;
use place::{Place, exists, is_link, link_of, names, read, write, write_executable};
use server_data::{EntityKind, LocalStore, cli_link_status, server_cli_path, sync_cli_link, terminal_cli_path};
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, BaseServices};
use shared_protocol::{INTEGRATION_SETTINGS_ID, IntegrationSettings};
use soguem_server::terminal_cli::{TerminalCliOptions, install};
use support::{matches, run};

const OLD_COPY: &str = "\x7fELF…/$bunfs/root/soguem…SOGUEM_CLI_PROXY_FIXED…x-soguem-protocol…";

fn temporary() -> Place {
    Place::new("terminal-cli-")
}

fn server_cli(data: &str) -> String {
    let path = server_cli_path(Some(data));
    write_executable(&path, "#!/bin/sh\necho server\n");
    path
}

mod 링크의_규칙 {
    use super::*;

    #[test]
    fn 비었으면_링크하고_이미_가리키면_그대로_둔다() {
        let home = temporary();
        let target = server_cli(&home.at("data"));
        let path = terminal_cli_path(Some(&home.path));
        assert_eq!(cli_link_status(&path, &target).unwrap().state.as_str(), "missing");
        matches(sync_cli_link(&path, &target).unwrap(), value!({ "state": "linked", "changed": true }));
        assert_eq!(link_of(&path), target);
        matches(sync_cli_link(&path, &target).unwrap(), value!({ "state": "linked", "changed": false }));
        assert_eq!(names(&home.at(".local/bin")), ["soguem"]);
    }

    #[test]
    fn 옛_설치_스크립트가_복사한_실행_파일과_체크아웃의_빌드_다른_데이터_폴더를_가리키는_링크는_갈아_끼운다_가리키던_것은_지우지_않는다() {
        let home = temporary();
        let target = server_cli(&home.at("data"));
        let path = terminal_cli_path(Some(&home.path));
        write(&path, OLD_COPY);
        matches(cli_link_status(&path, &target).unwrap(), value!({ "state": "stale", "found": "옛 설치 스크립트가 복사한 실행 파일" }));
        matches(sync_cli_link(&path, &target).unwrap(), value!({ "state": "linked", "changed": true }));
        assert!(is_link(&path));

        let build = home.at("src/soguem/tools/dist/soguem");
        write(&build, "build");
        for pointed in [build.clone(), home.at("gone/tools/dist/soguem"), server_cli_path(Some(&home.at("dev-data")))] {
            std::fs::remove_file(&path).unwrap();
            symlink(&pointed, &path).unwrap();
            matches(sync_cli_link(&path, &target).unwrap(), value!({ "state": "linked", "changed": true }));
            assert_eq!(link_of(&path), target);
        }
        assert_eq!(read(&build), "build");
    }

    #[test]
    fn 사람의_것_다른_파일_폴더_다른_이름을_가리키는_링크_은_건드리지_않고_막힘으로_알린다() {
        let home = temporary();
        let target = server_cli(&home.at("data"));
        let path = terminal_cli_path(Some(&home.path));
        write(&path, "#!/bin/sh\necho mine\n");
        matches(sync_cli_link(&path, &target).unwrap(), value!({ "state": "blocked", "changed": false, "found": "soguem CLI 가 아닌 파일" }));
        assert!(read(&path).contains("mine"));
        std::fs::remove_file(&path).unwrap();
        symlink("/opt/tools/my-soguem", &path).unwrap();
        matches(sync_cli_link(&path, &target).unwrap(), value!({ "state": "blocked", "found": "링크 → /opt/tools/my-soguem" }));
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        matches(sync_cli_link(&path, &target).unwrap(), value!({ "state": "blocked", "found": "폴더" }));
    }
}

struct Made {
    host: Rc<AppHost>,
    data: String,
    path: String,
    _home: Place,
}

fn make(automatic: bool, installed: bool) -> Made {
    let home = temporary();
    let data = home.at("data");
    if installed {
        server_cli(&data);
    }
    let store = LocalStore::temporary().unwrap();
    store.upsert(EntityKind::Setting, &IntegrationSettings { id: INTEGRATION_SETTINGS_ID.to_owned(), ..IntegrationSettings::default() }).unwrap();
    let init = AppHostInit { home: Some(home.path.clone()), ..AppHostInit::new(FakeServer::new(), store, |_| Ok(BaseServices::default())) };
    let host = AppHost::new(init).unwrap();
    host.r#use(install(&host, TerminalCliOptions { automatic: Some(automatic), data_directory: Some(data.clone()) })).unwrap();
    Made { host, data, path: terminal_cli_path(Some(&home.path)), _home: home }
}

mod 링크를_맞추는_때 {
    use super::*;

    #[test]
    fn 실데이터_폴더의_서버는_기동_뒤_터미널의_soguem_를_제_cli_로_링크한다() {
        run(async {
            let made = make(true, true);
            made.host.bootstrap().wait().await;
            assert_eq!(link_of(&made.path), server_cli_path(Some(&made.data)));
            made.host.shutdown().await;
        });
    }

    #[test]
    fn 개발_실행_테스트_서버는_만지지_않는다_같은_홈을_쓰면서_제_체크아웃의_cli_를_가리킨다() {
        run(async {
            let made = make(false, true);
            made.host.bootstrap().wait().await;
            assert!(!exists(&made.path));
            made.host.shutdown().await;
        });
    }

    #[test]
    fn 서버가_깐_cli_가_없으면_링크하지_않는다_쓰던_설치본을_끊긴_링크로_바꾸지_않는다() {
        run(async {
            let made = make(true, false);
            write(&made.path, OLD_COPY);
            made.host.bootstrap().wait().await;
            assert!(!is_link(&made.path));
            made.host.shutdown().await;
        });
    }
}
