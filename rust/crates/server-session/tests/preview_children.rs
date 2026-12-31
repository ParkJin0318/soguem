#[path = "../../server-data/tests/support/parent.rs"]
mod parent;

use std::fs;
use std::net::TcpListener;
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::rt;
use parent::{End, Parent};
use serde_json::json;
use server_session::{PreviewService, PreviewServiceInit, SystemSeams};
use shared_session::PreviewServerStatus;

const SERVER: &str = r#"use IO::Socket::INET;
my ($folder, $kind) = @ARGV;
alarm 60;
$SIG{TERM} = "IGNORE" if $kind eq "stubborn";
sub note { open(my $out, ">>", "$folder/pids") or die $!; print $out "$$\n"; close $out }
if (fork() == 0) { note(); sleep 60; exit }
note();
if ($kind eq "silent") { sleep 60; exit }
my $server = IO::Socket::INET->new(LocalAddr => "127.0.0.1", LocalPort => $ENV{PORT}, Listen => 5, ReuseAddr => 1) or die $!;
while (my $client = $server->accept()) { close $client }
"#;

#[test]
fn 부모_노릇을_맡으면_자식을_띄운다() {
    let Some((role, folder)) = parent::role() else { return };
    rt::run(async {
        let (action, kind) = role.split_once(' ').unwrap();
        let service = PreviewService::new(PreviewServiceInit {
            publish: Rc::new(|_, _| {}),
            environment: Rc::new(|| rt::ready(IndexMap::from([("PATH".to_owned(), "/usr/bin:/bin".to_owned())]))),
            seams: Some(Rc::new(SystemSeams)),
            ready_timeout_ms: Some(if kind == "silent" { 1_500 } else { 10_000 }),
        });
        service.track("s1", folder.to_str().unwrap());
        let started = service.start("s1", None).await.unwrap();
        let expected = if kind == "silent" { PreviewServerStatus::Stopped } else { PreviewServerStatus::Running };
        assert_eq!(started.status, expected, "{started:?}");
        while parent::pids(&folder).len() < 2 {
            rt::sleep(10).await;
        }
        if action == "stop" {
            service.stop("s1", None).unwrap();
        }
        parent::until_told(&folder).await;
        service.shutdown();
        std::process::exit(0);
    });
}

fn parent(role: &str, ignores_signals: bool) -> Parent {
    let folder = tempfile::Builder::new().prefix("kid-").tempdir().unwrap();
    let port = TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
    let kind = role.split_once(' ').unwrap().1;
    let args = [folder.path().join("server.pl").to_str().unwrap(), folder.path().to_str().unwrap(), kind].map(str::to_owned);
    let app = json!({ "name": "app", "runtimeExecutable": "/usr/bin/perl", "runtimeArgs": args, "port": port });
    fs::write(folder.path().join("server.pl"), SERVER).unwrap();
    fs::create_dir(folder.path().join(".claude")).unwrap();
    fs::write(folder.path().join(".claude/launch.json"), json!({ "configurations": [app] }).to_string()).unwrap();
    Parent::start("부모_노릇을_맡으면_자식을_띄운다", role, folder, ignores_signals)
}

#[test]
fn 멈춘_서버는_말을_듣지_않아도_손자까지_내려간다() {
    for (role, ignores_signals) in [("stop plain", false), ("stop plain", true), ("stop stubborn", false)] {
        parent(role, ignores_signals).leaves_nobody(2);
    }
}

#[test]
fn 제때_뜨지_못한_서버는_내려간다() {
    parent("hold silent", false).leaves_nobody(2);
}

#[test]
fn 부모가_끝나면_서버도_내려간다() {
    for end in [End::Leave, End::Terminate] {
        let mut parent = parent("hold plain", false);
        parent.end(end);
        parent.leaves_nobody(2);
    }
}
