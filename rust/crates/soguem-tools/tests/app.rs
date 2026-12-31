mod support;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use httpkit::{Address, Request, Response, Server, bind, handler};
use indexmap::IndexMap;
use jskit::regex::RegexExt;
use jskit::{Error, Value, json, re, rt, text, time, value};
use percent_encoding::percent_decode_str;
use shared_protocol::{CLI_CALL_HEADERS, CLI_PROTOCOL, CLI_PROTOCOL_HEADER, CLI_STREAM_TYPE};
use soguem_tools::app::client::{call_app, read_endpoint, relaunch_without_loopback_proxy, server_protocol};
use soguem_tools::app::format::{local_time, short_id};
use soguem_tools::app::protocol::{APP_ENDPOINT_FILE, APP_OPERATIONS};
use soguem_tools::commands::calendar::calendar_namespace;
use soguem_tools::commands::meeting::meeting_namespace;
use soguem_tools::commands::system::make_permissions_command;
use soguem_tools::core::errors::{AppUnavailableError, app_unavailable_error, wt_error_of};
use soguem_tools::core::io::MemoryIOInput;
use soguem_tools::core::output::SPOOL_HINTS;
use support::{EnvPatch, Outcome, patch_env, run_cli, test_ctx, with_env, words};
use tempfile::TempDir;

const TOKEN: &str = "cli-token";

fn sample() -> Value {
    value!([{
        "id": "3f2a9c1d-0000-4000-8000-000000000001", "title": "로그인 기기 관리", "status": "done",
        "scheduledAt": "2026-10-17T01:00:00Z", "hasSummary": true, "hasTranscript": true,
    }])
}

#[derive(Clone, Debug, PartialEq)]
struct Call {
    operation: String,
    args: Value,
    authorization: Option<String>,
}

#[derive(Clone, Default)]
struct Reply {
    status: Option<u16>,
    body: Value,
    lines: Option<Vec<Value>>,
    protocol: Option<i64>,
}

#[derive(Default)]
struct State {
    calls: RefCell<Vec<Call>>,
    replies: RefCell<HashMap<String, Reply>>,
    cwd: RefCell<Option<String>>,
}

struct App {
    server: Server,
    state: Rc<State>,
    home: TempDir,
    _env: EnvPatch,
}

#[derive(Debug)]
struct Exit {
    code: i32,
    message: String,
}

fn decoded(text: &str) -> String {
    percent_decode_str(text).decode_utf8().unwrap().into_owned()
}

fn temp(prefix: &str) -> TempDir {
    tempfile::Builder::new().prefix(prefix).tempdir().unwrap()
}

fn path_of(dir: &TempDir) -> String {
    dir.path().to_string_lossy().into_owned()
}

async fn answer(state: Rc<State>, request: Request) -> Response {
    let operation = decoded(request.path().trim_start_matches("/cli/"));
    let authorization = request.header("authorization").map(str::to_owned);
    *state.cwd.borrow_mut() = request.header(CLI_CALL_HEADERS.cwd).map(str::to_owned);
    let args = request.json().await.unwrap();
    state.calls.borrow_mut().push(Call { operation: operation.clone(), args, authorization });
    let reply = state.replies.borrow().get(&operation).cloned().unwrap_or_else(|| ok(Value::Null));
    let response = match &reply.lines {
        Some(lines) => {
            let body: String = lines.iter().map(|line| format!("{}\n", json::stringify(line))).collect();
            Response::bytes(200, body).with("content-type", CLI_STREAM_TYPE)
        }
        None => Response::json(reply.status.unwrap_or(200), &reply.body),
    };
    match reply.protocol {
        Some(protocol) => response.with(CLI_PROTOCOL_HEADER, &protocol.to_string()),
        None => response,
    }
}

fn ok(value: Value) -> Reply {
    Reply { body: value!({ "ok": true, "value": value }), ..Reply::default() }
}

fn missing(operation: &str, protocol: Option<i64>) -> Reply {
    let body = value!({ "ok": false, "error": format!("알 수 없는 연산입니다: {operation}") });
    Reply { status: Some(404), body, protocol, ..Reply::default() }
}

fn lines(lines: &[Value]) -> Reply {
    Reply { lines: Some(lines.to_vec()), ..Reply::default() }
}

impl App {
    fn start() -> App {
        let home = temp("soguem-cli-");
        let env = with_env(&[("SOGUEM_CLI_APP_HOME", Some(&path_of(&home)))]);
        let state = Rc::new(State::default());
        let served = state.clone();
        let server = bind(Address::loopback(0), handler(move |request| answer(served.clone(), request))).unwrap();
        let app = App { server, state, home, _env: env };
        app.write_endpoint(app.server.port());
        app
    }

    fn write_endpoint(&self, port: u16) {
        let endpoint = value!({ "port": port, "token": TOKEN, "pid": std::process::id() });
        std::fs::write(self.home.path().join(APP_ENDPOINT_FILE), json::stringify(&endpoint)).unwrap();
    }

    fn reply(&self, operation: &str, reply: Reply) {
        self.state.replies.borrow_mut().insert(operation.to_owned(), reply);
    }

    fn calls(&self) -> Vec<Call> {
        self.state.calls.borrow().clone()
    }

    fn args(&self) -> Vec<Value> {
        self.calls().into_iter().map(|call| call.args).collect()
    }

    fn sent(&self) -> Vec<(String, Value)> {
        self.calls().into_iter().map(|call| (call.operation, call.args)).collect()
    }

    fn forget(&self) {
        self.state.calls.borrow_mut().clear();
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.server.stop(true);
    }
}

async fn cli(argv: &[&str]) -> Outcome {
    run_cli(argv, MemoryIOInput::default()).await
}

async fn run(line: &[&str]) -> Result<String, Exit> {
    let outcome = cli(&[line, &["-q"]].concat()).await;
    if outcome.code != 0 {
        return Err(Exit { code: outcome.code, message: outcome.stderr });
    }
    Ok(outcome.stdout)
}

async fn shown(line: &str) -> String {
    let argv = words(line);
    run(&argv.iter().map(String::as_str).collect::<Vec<_>>()).await.unwrap()
}

async fn refused(line: &str) -> Exit {
    let argv = words(line);
    run(&argv.iter().map(String::as_str).collect::<Vec<_>>()).await.unwrap_err()
}

fn outcome(code: i32, stdout: &str, stderr: &str) -> Outcome {
    Outcome { code, stdout: stdout.to_owned(), stderr: stderr.to_owned() }
}

fn patched(mut base: Value, patch: Value) -> Value {
    for (key, value) in patch.as_object().unwrap() {
        base[key] = value.clone();
    }
    base
}

#[test]
fn 데이터_폴더의_접속_정보로_post_cli_연산_을_부르고_값을_돌려준다() {
    rt::run(async {
        let app = App::start();
        app.reply(APP_OPERATIONS.meeting_list, ok(sample()));
        assert_eq!(call_app(APP_OPERATIONS.meeting_list, &value!({ "limit": 5 })).await.unwrap(), sample());
        assert_eq!(app.calls(), [Call { operation: "meeting.list".to_owned(), args: value!({ "limit": 5 }), authorization: Some(format!("Bearer {TOKEN}")) }]);
    });
}

#[test]
fn 접속_정보가_없거나_깨졌거나_데몬이_죽었으면_앱이_떠_있지_않다고_종료_코드_4_로_끝난다() {
    let empty = temp("soguem-cli-none-");
    let home = path_of(&empty);
    let failure = || read_endpoint(&home).unwrap_err();
    let write = |body: &str| std::fs::write(empty.path().join(APP_ENDPOINT_FILE), body).unwrap();
    assert!(failure().is::<AppUnavailableError>());
    assert!(failure().message().contains(&format!("soguem 서버가 떠 있지 않습니다 ({home})")));
    write("{");
    assert!(failure().message().contains("soguem 앱의 접속 정보를 읽을 수 없습니다"));
    write(&json::stringify(&value!({ "port": 1, "token": TOKEN })));
    assert!(failure().message().contains("soguem 앱의 접속 정보가 깨졌습니다"));
    write(&json::stringify(&value!({ "port": 1, "token": TOKEN, "pid": 99_999_999 })));
    assert!(failure().message().contains("soguem 서버가 떠 있지 않습니다"));
    assert_eq!(wt_error_of(&app_unavailable_error("x", None)).unwrap().exit_code, 4);
}

#[test]
fn 데몬의_실패는_그_까닭으로_없는_연산은_모듈_버전_안내로_거절된_토큰은_앱_미기동으로_끝난다() {
    rt::run(async {
        let app = App::start();
        app.reply(APP_OPERATIONS.meeting_show, Reply { body: value!({ "ok": false, "error": "없는 미팅 id 입니다: FFFF" }), ..Reply::default() });
        app.reply(APP_OPERATIONS.meeting_list, missing("meeting.list", None));
        app.reply(APP_OPERATIONS.calendar_events, Reply { status: Some(401), body: value!("unauthorized"), ..Reply::default() });
        let failure = call_app(APP_OPERATIONS.meeting_show, &value!({ "id": "FFFF" })).await.unwrap_err();
        assert_eq!(failure.message(), "없는 미팅 id 입니다: FFFF");
        assert_eq!(wt_error_of(&failure).unwrap().exit_code, 1);
        let unknown = call_app(APP_OPERATIONS.meeting_list, &value!({})).await.unwrap_err();
        assert!(unknown.message().contains("이 서버에서 쓸 수 없는 명령입니다 (meeting.list)"));
        assert!(call_app(APP_OPERATIONS.calendar_events, &value!({})).await.unwrap_err().is::<AppUnavailableError>());
    });
}

#[test]
fn 흐르는_답의_진행_줄은_stderr_로_끝의_실패는_서버가_실은_종료_코드_안내로_끝난다_q_면_진행_줄을_쓰지_않는다() {
    rt::run(async {
        let app = App::start();
        app.reply(
            APP_OPERATIONS.meeting_list,
            lines(&[
                value!({ "log": "▸ 찾는 중" }),
                value!({ "tick": true }),
                value!({ "ok": false, "error": "미팅 모듈이 꺼져 있습니다", "hint": "앱 설정에서 켜세요", "exitCode": 3 }),
            ]),
        );
        let loud = cli(&["meeting", "list"]).await;
        assert_eq!(loud, outcome(3, "", "▸ 찾는 중\nerror: 미팅 모듈이 꺼져 있습니다\nhint:  앱 설정에서 켜세요\n"));
        assert!(!cli(&["meeting", "list", "-q"]).await.stderr.contains("찾는 중"));
        app.reply(APP_OPERATIONS.meeting_list, lines(&[value!({ "ok": false, "error": "dry-run: 지운다", "exitCode": 0, "dryRun": true })]));
        assert_eq!(cli(&["meeting", "list"]).await, outcome(0, "dry-run: 지운다\n", ""));
    });
}

#[test]
fn 없는_연산의_안내는_서버가_실은_계약_판으로_가른다_같으면_꺼진_모듈_다르거나_없으면_옛것인_쪽() {
    rt::run(async {
        let app = App::start();
        let hint = async |protocol: Option<i64>| -> String {
            app.reply(APP_OPERATIONS.meeting_list, missing("meeting.list", protocol));
            let error: Error = call_app(APP_OPERATIONS.meeting_list, &value!({})).await.unwrap_err();
            wt_error_of(&error).unwrap().hint.clone().unwrap()
        };
        assert_eq!(hint(Some(CLI_PROTOCOL)).await, "앱 설정에서 그 모듈을 켰는지 보세요.");
        assert_eq!(
            hint(None).await,
            format!(
                "앱 설정에서 그 모듈을 켰는지 보세요. 켰다면 soguem 서버가 이 CLI 보다 옛것입니다(계약 판 서버 표시 없음 · CLI {CLI_PROTOCOL}). 서버가 새 실행본으로 갈아타기 전이면 `soguem server restart --confirm` 으로 지금 갈아탑니다. 그래도 같으면 앱을 다시 설치하세요."
            )
        );
        assert!(hint(Some(CLI_PROTOCOL + 1)).await.contains(&format!("켰다면 이 CLI 가 soguem 서버보다 옛것입니다(계약 판 서버 {} · CLI {CLI_PROTOCOL}). 오래 떠 있던 프로세스(터미널 MCP 등)면 다시 띄우고, 아니면 `ls -l ~/.local/bin/soguem` 가 서버가 깐 CLI(<데이터 폴더>/server/bin/soguem)를 가리키는지 보세요.", CLI_PROTOCOL + 1)));
    });
}

fn feed(patch: Value) -> Value {
    patched(value!({ "state": "ready", "timeZone": "Asia/Seoul", "from": "", "to": "", "events": [] }), patch)
}

fn event(patch: Value) -> Value {
    let base = value!({
        "id": "e", "title": "", "date": "2026-10-20", "timeLabel": "종일", "start": "", "end": "", "allDay": true,
        "isPrivate": false, "isTentative": false, "isRecurring": false,
    });
    patched(base, patch)
}

#[test]
fn 판이_다른_서버의_답은_돌되_어느_쪽이_옛것인지_stderr_에_한_번_알린다_같거나_판이_없거나_q_면_알리지_않는다() {
    rt::run(async {
        let app = App::start();
        let stderr = async |protocol: Option<i64>, quiet: bool| -> String {
            app.reply(APP_OPERATIONS.calendar_events, Reply { protocol, ..ok(feed(value!({}))) });
            let argv: &[&str] = if quiet { &["calendar", "today", "-q"] } else { &["calendar", "today"] };
            cli(argv).await.stderr
        };
        assert_eq!(
            stderr(Some(CLI_PROTOCOL - 1), false).await,
            format!(
                "참고: soguem 서버가 이 CLI 보다 옛것입니다(계약 판 서버 {} · CLI {CLI_PROTOCOL}). 서버가 새 실행본으로 갈아타기 전이면 `soguem server restart --confirm` 으로 지금 갈아탑니다. 그래도 같으면 앱을 다시 설치하세요.\n",
                CLI_PROTOCOL - 1
            )
        );
        assert_eq!(stderr(Some(CLI_PROTOCOL - 1), true).await, "");
        assert_eq!(stderr(Some(CLI_PROTOCOL), false).await, "");
        assert_eq!(stderr(None, false).await, "");
        assert_eq!(server_protocol(), Some(None));
    });
}

#[test]
fn 호출의_곁_작업_폴더_을_요청_머리로_싣는다() {
    rt::run(async {
        let app = App::start();
        cli(&["meeting", "list", "-q"]).await;
        let cwd = app.state.cwd.borrow().clone().unwrap_or_default();
        assert_eq!(decoded(&cwd), std::env::current_dir().unwrap().to_string_lossy());
    });
}

#[test]
fn 닿지_않는_포트는_앱_미기동으로_끝난다() {
    rt::run(async {
        let app = App::start();
        let closed = bind(Address::loopback(0), handler(|_| async { Response::text(200, "") })).unwrap();
        let port = closed.port();
        closed.stop(true);
        app.write_endpoint(port);
        assert!(call_app(APP_OPERATIONS.meeting_list, &value!({})).await.unwrap_err().is::<AppUnavailableError>());
    });
}

fn env_of(pairs: &[(&str, &str)]) -> IndexMap<String, String> {
    pairs.iter().map(|&(name, value)| (name.to_owned(), value.to_owned())).collect()
}

#[test]
fn 다시_띄울지는_프록시_env_로_가른다_프록시가_없거나_루프백이_이미_빠지거나_다시_띄운_프로세스면_띄우지_않는다() {
    let relaunched = |pairs: &[(&str, &str)]| relaunch_without_loopback_proxy(&env_of(pairs), &[]);
    assert_eq!(relaunched(&[]), None);
    assert_eq!(relaunched(&[("HTTPS_PROXY", "http://proxy:8080")]), None);
    assert_eq!(relaunched(&[("HTTP_PROXY", "http://proxy:8080"), ("NO_PROXY", "corp, 127.0.0.1")]), None);
    assert_eq!(relaunched(&[("http_proxy", "http://proxy:8080"), ("SOGUEM_CLI_PROXY_FIXED", "1")]), None);
}

#[test]
fn list_는_날짜_형식과_날수를_먼저_거른다() {
    rt::run(async {
        let app = App::start();
        app.reply(APP_OPERATIONS.calendar_events, ok(feed(value!({}))));
        shown("calendar list --from 2026-10-20 --days 3").await;
        assert_eq!(app.args()[0], value!({ "from": "2026-10-20", "days": 3 }));
        assert!(refused("calendar list --from 10/20").await.message.contains("--from 은 YYYY-MM-DD 입니다: 10/20"));
        assert!(refused("calendar list --days 0").await.message.contains("--days 는 1~62 의 정수입니다."));
    });
}

#[test]
fn 피드가_없으면_설정을_가리키며_실패한다() {
    rt::run(async {
        let app = App::start();
        app.reply(APP_OPERATIONS.calendar_events, ok(feed(value!({ "state": "unconfigured" }))));
        assert!(refused("calendar today").await.message.contains("앱에 일정 피드가 없습니다."));
    });
}

#[test]
fn today_는_날짜별로_묶어_시간_라벨과_제목을_그린다() {
    rt::run(async {
        let app = App::start();
        app.reply(
            APP_OPERATIONS.calendar_events,
            ok(feed(value!({ "events": [
                event(value!({ "id": "a", "title": "워크숍", "date": "2026-10-06" })),
                event(value!({
                    "id": "b", "title": "주간 회의", "date": "2026-10-06", "timeLabel": "10:00~11:00", "allDay": false, "location": "3층", "isRecurring": true,
                })),
            ] }))),
        );
        assert_eq!(shown("calendar today").await, "2026-10-06\n  종일          워크숍\n  10:00~11:00 주간 회의 · 3층 (반복)\n");
    });
}

#[test]
fn 받는_중이면_또_직전_피드로_답했으면_그_사실을_stderr_에_알리고_그대로_그린다_q_는_안내만_지운다() {
    rt::run(async {
        let app = App::start();
        app.reply(APP_OPERATIONS.calendar_events, ok(feed(value!({ "state": "loading" }))));
        assert_eq!(cli(&["calendar", "today"]).await, outcome(0, "일정이 없습니다.\n", "앱이 아직 일정을 받는 중입니다. 잠시 뒤 다시 실행하세요.\n"));

        app.reply(
            APP_OPERATIONS.calendar_events,
            ok(feed(value!({
                "message": "피드를 받지 못했습니다(HTTP 503).",
                "events": [
                    event(value!({
                        "id": "a", "title": "디자인 리뷰", "timeLabel": "14:00~15:00", "allDay": false, "isTentative": true, "isRecurring": true,
                        "meetingURL": "https://meet.example.com/abc",
                    })),
                    event(value!({ "id": "b", "title": "휴가", "date": "2026-10-21" })),
                ],
            }))),
        );
        assert_eq!(
            cli(&["calendar", "list", "--days", "2"]).await,
            outcome(
                0,
                "2026-10-20\n  14:00~15:00 디자인 리뷰 (미정·반복)\n              https://meet.example.com/abc\n\n2026-10-21\n  종일          휴가\n",
                "피드를 받지 못했습니다(HTTP 503). 직전에 받은 일정입니다.\n",
            )
        );
        assert_eq!(cli(&["calendar", "today", "-q"]).await.stderr, "");
        assert_eq!(app.args(), [value!({ "days": 1 }), value!({ "days": 2 }), value!({ "days": 1 })]);
    });
}

#[test]
fn 피드를_받지_못했으면_앱이_준_까닭_없으면_기본_문구_으로_종료_코드_1_로_끝난다() {
    rt::run(async {
        let app = App::start();
        app.reply(APP_OPERATIONS.calendar_events, ok(feed(value!({ "state": "failed", "message": "피드 주소가 404 를 답했습니다." }))));
        assert_eq!(cli(&["calendar", "today"]).await, outcome(1, "", "error: 피드 주소가 404 를 답했습니다.\n"));
        app.reply(APP_OPERATIONS.calendar_events, ok(feed(value!({ "state": "failed" }))));
        assert_eq!(cli(&["calendar", "today"]).await, outcome(1, "", "error: 일정을 불러오지 못했습니다.\n"));
    });
}

#[test]
fn list_는_날짜를_주지_않으면_7일만_보내고_format_json_은_앱의_답을_그대로_낸다() {
    rt::run(async {
        let app = App::start();
        let value = feed(value!({ "from": "2026-10-20", "to": "2026-10-27", "events": [event(value!({ "title": "워크숍" }))] }));
        app.reply(APP_OPERATIONS.calendar_events, ok(value.clone()));
        assert_eq!(json::parse(&shown("calendar list --format json").await).unwrap(), value);
        assert_eq!(app.args(), [value!({ "days": 7 })]);
    });
}

fn links(patch: Value) -> Value {
    let base = value!({
        "skillsDir": "/Users/acme/.claude/skills", "packsRoot": "/Users/acme/src/soguem/packs", "stale": [],
        "rows": [
            { "name": "calendar", "state": "linked", "label": "실림", "link": "/Users/acme/.claude/skills/soguem-calendar", "target": "/Users/acme/src/soguem/packs/soguem-calendar" },
            { "name": "genui", "state": "appOnly", "label": "앱 세션에만", "link": "/Users/acme/.claude/skills/soguem-genui", "target": "/Users/acme/src/soguem/packs/soguem-genui", "detail": "도구가 앱 프로세스 안에만 있습니다." },
            { "name": "meeting", "state": "missing", "label": "링크 없음", "link": "/Users/acme/.claude/skills/soguem-meeting", "target": "/Users/acme/src/soguem/packs/soguem-meeting" },
        ],
    });
    patched(base, patch)
}

#[test]
fn status_는_서버에_묻고_팩마다_상태를_그린다_맞출_것이_남았으면_link_를_가리킨다() {
    rt::run(async {
        let app = App::start();
        app.reply(APP_OPERATIONS.packs_status, ok(links(value!({ "stale": ["/Users/acme/.claude/skills/soguem-old"] }))));
        assert_eq!(
            shown("packs status").await,
            [
                "링크 자리  /Users/acme/.claude/skills",
                "팩 자리  /Users/acme/src/soguem/packs",
                "",
                "  calendar  실림",
                "  genui     앱 세션에만 — 도구가 앱 프로세스 안에만 있습니다.",
                "  meeting   링크 없음",
                "지울 링크  /Users/acme/.claude/skills/soguem-old",
                "",
                "맞추려면 soguem packs link",
                "",
            ]
            .join("\n")
        );
        assert_eq!(app.sent(), [("packs.status".to_owned(), value!({}))]);
    });
}

#[test]
fn link_는_confirm_없이_서버에_맞추게_하고_바꾼_것을_그린다_실패가_있으면_종료_코드_1() {
    rt::run(async {
        let app = App::start();
        app.reply(
            APP_OPERATIONS.packs_link,
            ok(links(value!({
                "rows": [{ "name": "meeting", "state": "linked", "label": "실림", "link": "/Users/acme/.claude/skills/soguem-meeting", "target": "/Users/acme/src/soguem/packs/soguem-meeting" }],
                "created": ["/Users/acme/.claude/skills/soguem-meeting"], "removed": ["/Users/acme/.claude/skills/soguem-old"],
            }))),
        );
        assert_eq!(
            shown("packs link").await,
            [
                "링크 자리  /Users/acme/.claude/skills",
                "팩 자리  /Users/acme/src/soguem/packs",
                "",
                "  meeting  실림",
                "만듦  /Users/acme/.claude/skills/soguem-meeting",
                "지움  /Users/acme/.claude/skills/soguem-old",
                "",
            ]
            .join("\n")
        );
        assert_eq!(app.sent(), [("packs.link".to_owned(), value!({}))]);

        app.reply(APP_OPERATIONS.packs_link, ok(links(value!({ "rows": [], "created": [], "removed": [], "failed": ["/Users/acme/.claude/skills: EACCES"] }))));
        let failed = cli(&["packs", "link", "-q"]).await;
        assert_eq!(failed.code, 1);
        assert!(failed.stdout.contains("실패  /Users/acme/.claude/skills: EACCES"));
    });
}

#[test]
fn speaker_는_이름이나_clear_중_하나만_받는다() {
    rt::run(async {
        let app = App::start();
        let meeting = value!({ "id": "M", "title": "t", "status": "done", "scheduledAt": "2026-10-17T01:00:00Z", "hasSummary": false, "hasTranscript": false });
        app.reply(APP_OPERATIONS.meeting_rename_speaker, ok(value!({ "meeting": meeting, "speakers": [], "text": "" })));
        shown("meeting speaker M1234567 상대1 홍 길동").await;
        shown("meeting speaker M1234567 상대1 --clear").await;
        assert_eq!(app.args(), [value!({ "id": "M1234567", "label": "상대1", "name": "홍 길동" }), value!({ "id": "M1234567", "label": "상대1", "name": "" })]);
        assert_eq!(refused("meeting speaker M1234567 상대1").await.code, 2);
        assert_eq!(refused("meeting speaker M1234567 상대1 김 --clear").await.code, 2);
    });
}

#[test]
fn list_는_검색어를_잇고_상한_기본_20_을_보낸다() {
    rt::run(async {
        let app = App::start();
        app.reply(APP_OPERATIONS.meeting_list, ok(value!([])));
        shown("meeting list 릴리스 일정").await;
        shown("meeting list -n 5").await;
        assert_eq!(app.args(), [value!({ "query": "릴리스 일정", "limit": 20 }), value!({ "limit": 5 })]);
    });
}

const STARTED_AT: &str = "2026-10-17T01:02:00Z";
const SCHEDULED_AT: &str = "2026-10-18T00:30:00Z";
const MEETING_ID: &str = "3F2A9C1D-0000-4000-8000-000000000001";

fn meeting(patch: Value) -> Value {
    let base = value!({
        "id": MEETING_ID, "title": "주간 릴리스 점검", "status": "done", "scheduledAt": "2026-10-17T01:00:00Z", "startedAt": STARTED_AT,
        "durationSeconds": 3725, "hasSummary": true, "hasTranscript": true,
    });
    patched(base, patch)
}

fn scheduled() -> Value {
    value!({ "id": "M2", "title": "스크럼", "status": "scheduled", "scheduledAt": SCHEDULED_AT, "hasSummary": false, "hasTranscript": false })
}

fn document() -> Value {
    value!({
        "meeting": meeting(value!({})), "speakers": [{ "label": "나" }, { "label": "상대1", "name": "홍길동" }],
        "text": "## 결정\n\n- 금요일에 올린다",
    })
}

fn head() -> Vec<String> {
    vec![
        "# 주간 릴리스 점검".to_owned(),
        format!("id: {MEETING_ID}"),
        format!("{} · 1시간 2분 · done", local_time(STARTED_AT)),
        "화자: 나, 홍길동(상대1)".to_owned(),
    ]
}

#[test]
fn list_는_앞_여덟_자_id_시작_없으면_예정_시각_길이_상태_제목을_그린다() {
    rt::run(async {
        let app = App::start();
        app.reply(APP_OPERATIONS.meeting_list, ok(value!([meeting(value!({})), meeting(value!({ "id": "M3", "durationSeconds": 1500 })), scheduled()])));
        let table = shown("meeting list").await;
        let rows: Vec<&str> = text::trim_end(&table).split('\n').map(text::trim_end).collect();
        assert!(re!(r"^id +at +length +status +title$").test(rows[0]), "{}", rows[0]);
        let started = local_time(STARTED_AT);
        let scheduled_at = local_time(SCHEDULED_AT);
        let cells: Vec<Vec<&str>> =
            rows[2..].iter().map(|line| re!(r" {2,}").split(line).map(Result::unwrap).filter(|cell| !cell.is_empty()).collect()).collect();
        assert_eq!(
            cells,
            [
                vec!["3F2A9C1D", &started, "1시간 2분", "done", "주간 릴리스 점검"],
                vec!["M3", &started, "25분", "done", "주간 릴리스 점검"],
                vec!["M2", &scheduled_at, "scheduled", "스크럼"],
            ]
        );
        assert_eq!(
            shown("meeting list --format md").await,
            [
                format!("- **주간 릴리스 점검** `3F2A9C1D` — {started} · 1시간 2분"),
                format!("- **주간 릴리스 점검** `M3` — {started} · 25분"),
                format!("- **스크럼** `M2` — {scheduled_at}"),
                String::new(),
            ]
            .join("\n")
        );
        app.reply(APP_OPERATIONS.meeting_list, ok(value!([])));
        assert_eq!(shown("meeting list").await, "미팅이 없습니다.\n");
    });
}

#[test]
fn show_는_part_를_보내고_기본_summary_머리에_화자를_단다_본문이_비면_그_부분이_없다고_적는다() {
    rt::run(async {
        let app = App::start();
        app.reply(APP_OPERATIONS.meeting_show, ok(document()));
        let whole = [head(), vec![String::new(), "## 결정\n\n- 금요일에 올린다".to_owned(), String::new()]].concat().join("\n");
        assert_eq!(shown("meeting show 3f2a").await, whole);
        app.reply(APP_OPERATIONS.meeting_show, ok(value!({ "meeting": scheduled(), "speakers": [], "text": "  " })));
        let transcript = shown("meeting show M2 --part transcript").await;
        let summary = shown("meeting show M2").await;
        assert_eq!(transcript, ["# 스크럼", "id: M2", &format!("{} · scheduled", local_time(SCHEDULED_AT)), "", "(전사가 없습니다)", ""].join("\n"));
        assert!(summary.ends_with("\n(요약이 없습니다)\n"));
        assert_eq!(
            app.args(),
            [value!({ "id": "3f2a", "part": "summary" }), value!({ "id": "M2", "part": "transcript" }), value!({ "id": "M2", "part": "summary" })]
        );
        app.forget();
        assert!(refused("meeting show M2 --part notes").await.message.contains("알 수 없는 --part: notes"));
        assert!(refused("meeting show").await.message.contains("id 가 필요합니다."));
        assert_eq!(app.calls(), []);
    });
}

#[test]
fn rename_은_뒤의_위치_인자를_제목으로_이어_보내고_제목이_없으면_부르지_않는다() {
    rt::run(async {
        let app = App::start();
        app.reply(APP_OPERATIONS.meeting_rename, ok(meeting(value!({ "title": "주간 릴리스 점검 2" }))));
        assert_eq!(shown("meeting rename 3f2a 주간 릴리스 점검 2").await, "3F2A9C1D  주간 릴리스 점검 2\n");
        assert_eq!(app.sent(), [("meeting.rename".to_owned(), value!({ "id": "3f2a", "title": "주간 릴리스 점검 2" }))]);
        app.forget();
        let refused = refused("meeting rename 3f2a").await;
        assert_eq!(refused.code, 2);
        assert!(refused.message.contains("새 제목이 필요합니다."));
        assert_eq!(app.calls(), []);
    });
}

#[test]
fn delete_는_confirm_없이_지울_미팅의_머리만_보이고_멈춘다_붙이면_meeting_show_가_돌려준_전체_id_로_지운다() {
    rt::run(async {
        let app = App::start();
        app.reply(APP_OPERATIONS.meeting_show, ok(document()));
        app.reply(APP_OPERATIONS.meeting_delete, ok(meeting(value!({}))));
        let preview = [
            vec!["dry-run: 미팅 삭제 — 녹음 파일까지 (되돌릴 수 없음)".to_owned(), String::new()],
            head(),
            vec![String::new(), "실제로 실행하려면 --confirm 을 붙이세요.".to_owned(), String::new()],
        ]
        .concat()
        .join("\n");
        assert_eq!(shown("meeting delete 3f2a").await, preview);
        assert_eq!(app.calls().into_iter().map(|call| call.operation).collect::<Vec<_>>(), ["meeting.show"]);

        app.forget();
        assert_eq!(shown("meeting delete 3f2a --confirm").await, "지웠습니다: 3F2A9C1D  주간 릴리스 점검\n");
        assert_eq!(app.sent(), [("meeting.show".to_owned(), value!({ "id": "3f2a" })), ("meeting.delete".to_owned(), value!({ "id": MEETING_ID }))]);
    });
}

struct WorkingDir(std::path::PathBuf);

impl WorkingDir {
    fn enter(dir: &std::path::Path) -> Self {
        let back = std::env::current_dir().unwrap();
        std::env::set_current_dir(dir).unwrap();
        WorkingDir(back)
    }
}

impl Drop for WorkingDir {
    fn drop(&mut self) {
        std::env::set_current_dir(&self.0).unwrap();
    }
}

#[test]
fn export_는_앱이_준_markdown_을_파일_한_장으로_쓴다_기본은_지금_디렉터리의_앱이_준_이름_있는_파일은_force_없이_덮지_않는다() {
    rt::run(async {
        let app = App::start();
        let markdown = "# 주간 릴리스 점검\n\n## 요약\n\n- 금요일에 올린다";
        let file_name = "2026-10-17-주간-릴리스-점검.md";
        app.reply(APP_OPERATIONS.meeting_export, ok(value!({ "meeting": meeting(value!({})), "fileName": file_name, "markdown": markdown })));
        let dir = temp("soguem-meeting-export-");
        {
            let _cwd = WorkingDir::enter(dir.path());
            let target = dir.path().canonicalize().unwrap().join(file_name);
            let read = || std::fs::read_to_string(&target).unwrap();
            assert_eq!(shown("meeting export 3f2a").await, format!("내보냈습니다: {}\n", target.display()));
            assert_eq!(read(), format!("{markdown}\n"));
            assert_eq!(app.sent(), [("meeting.export".to_owned(), value!({ "id": "3f2a" }))]);

            std::fs::write(&target, "사람이 고친 것").unwrap();
            let refused = refused("meeting export 3f2a").await;
            assert_eq!(refused.code, 1);
            assert!(refused.message.contains(&format!("이미 있는 파일입니다: {}", target.display())));
            assert_eq!(read(), "사람이 고친 것");
            shown("meeting export 3f2a --force").await;
            assert_eq!(read(), format!("{markdown}\n"));

            let out = dir.path().join("다른-이름.md");
            assert_eq!(shown(&format!("meeting export 3f2a --out {}", out.display())).await, format!("내보냈습니다: {}\n", out.display()));
            assert_eq!(std::fs::read_to_string(&out).unwrap(), format!("{markdown}\n"));
        }
        assert!(refused("meeting export").await.message.contains("id 가 필요합니다."));
    });
}

#[test]
fn speaker_는_화자를_고친_문서의_머리를_그린다() {
    rt::run(async {
        let app = App::start();
        app.reply(APP_OPERATIONS.meeting_rename_speaker, ok(document()));
        assert_eq!(shown("meeting speaker 3f2a 상대1 홍길동").await, format!("{}\n", head().join("\n")));
    });
}

#[test]
fn 출력이_문턱을_넘으면_요약_한_줄과_저장한_파일_경로만_낸다_요약은_커맨드마다_무엇이_몇_개인지_말한다() {
    rt::run(async {
        let app = App::start();
        let cache = temp("soguem-cli-spool-");
        let meeting =
            value!({ "id": "M1", "title": "스크럼", "status": "done", "scheduledAt": "2026-10-17T01:00:00Z", "hasSummary": false, "hasTranscript": false });
        app.reply(APP_OPERATIONS.meeting_list, ok(value!([meeting])));
        app.reply(APP_OPERATIONS.calendar_events, ok(feed(value!({ "events": [event(value!({ "id": "a", "title": "워크숍" }))] }))));
        let _cache = patch_env(&[("SOGUEM_CLI_CACHE_DIR", Some(&path_of(&cache)))]);
        let mut summaries: Vec<String> = Vec::new();
        for argv in [["meeting", "list"], ["calendar", "today"]] {
            let outcome = cli(&[&argv[..], &["--spool-threshold", "1", "-q"]].concat()).await;
            let lines: Vec<&str> = outcome.stdout.split('\n').collect();
            assert_eq!((outcome.code, &lines[3..]), (0, &[""][..]));
            assert!(lines[1].starts_with("출력이 커서 파일로 저장했습니다 ("));
            assert!(lines[1].contains(&format!("): {}/out/", path_of(&cache))));
            assert_eq!(lines[2], "필요한 부분만 Read 하세요.");
            summaries.push(lines[0].to_owned());
        }
        assert_eq!(summaries, ["미팅 1개", "일정 1개"]);
    });
}

#[test]
fn 원천_문서_미팅_는_스풀_안내가_끝까지_읽으라고_한다_결정은_요약_끝에_모인다() {
    rt::run(async {
        let app = App::start();
        let cache = temp("soguem-cli-spool-");
        let meeting =
            value!({ "id": "M1", "title": "스크럼", "status": "done", "scheduledAt": "2026-10-17T01:00:00Z", "hasSummary": true, "hasTranscript": false });
        app.reply(APP_OPERATIONS.meeting_show, ok(value!({ "meeting": meeting, "speakers": [], "text": "## 결정 사항\n\n- 20개까지 보인다" })));
        let _cache = patch_env(&[("SOGUEM_CLI_CACHE_DIR", Some(&path_of(&cache)))]);
        let outcome = cli(&["meeting", "show", "3f2a", "--spool-threshold", "1", "-q"]).await;
        assert_eq!(outcome.stdout.split('\n').nth(2), Some(SPOOL_HINTS.whole));
    });
}

#[test]
fn local_time_은_이_맥의_시간대로_분까지_그리고_읽지_못하는_값은_그대로_둔다() {
    let at = time::from_local(2026, 10, 7, 9, 5, 30).unwrap();
    assert_eq!(local_time(&time::iso(at)), "2026-10-07 09:05");
    assert_eq!(local_time("어제"), "어제");
}

#[test]
fn short_id_는_uuid_만_앞_여덟_자로_줄인다() {
    assert_eq!(short_id("3f2a9c1d-0000-4000-8000-000000000001"), "3f2a9c1d");
    assert_eq!(short_id("gh-review-req-app-42"), "gh-review-req-app-42");
}

#[test]
fn 앱_쓰기와_삭제는_읽기_전용_허용_목록에서_빠진다() {
    let permissions = make_permissions_command(|| vec![calendar_namespace(), meeting_namespace()]);
    let given = test_ctx(&[], MemoryIOInput::default());
    let ctx = Rc::new(given.ctx);
    rt::run(async move { (permissions.run)(ctx).await }).unwrap();
    let written = given.io.written();
    assert_eq!(
        text::trim(&written.stdout).split('\n').collect::<Vec<_>>(),
        [
            "Bash(soguem calendar today:*)",
            "Bash(soguem calendar list:*)",
            "Bash(soguem meeting list:*)",
            "Bash(soguem meeting show:*)",
            "Bash(soguem meeting export:*)",
        ]
    );
}

fn remote_status(patch: Value) -> Value {
    let base = value!({
        "listening": true, "port": 47615, "pwaAvailable": true,
        "tailscale": { "installed": true, "loggedIn": true, "dnsName": "mac.tail1234.ts.net", "loginName": "me@example.com", "httpsEnabled": true, "phones": [] },
        "serve": { "configured": false, "funnel": false }, "allowedLogins": ["me@example.com"], "devices": [],
    });
    patched(base, patch)
}

#[test]
fn status_는_리스너_serve_허용_로그인을_줄마다_그린다() {
    rt::run(async {
        let app = App::start();
        app.reply(APP_OPERATIONS.remote_status, ok(remote_status(value!({}))));
        let text = shown("remote status").await;
        assert!(text.contains("리스너  127.0.0.1:47615\n"));
        assert!(text.contains("serve  등록 안 됨 (soguem remote serve --confirm)\n"));
        assert!(text.contains("허용 로그인  me@example.com\n"));
    });
}

#[test]
fn serve_는_confirm_을_서버로_넘기고_걸지_못하면_tailscale_의_말로_실패한다() {
    rt::run(async {
        let app = App::start();
        let status = remote_status(value!({ "serve": { "configured": true, "funnel": false, "url": "https://mac.tail1234.ts.net" } }));
        app.reply(APP_OPERATIONS.remote_serve, ok(value!({ "ok": true, "output": "", "status": status })));
        assert!(shown("remote serve --confirm").await.starts_with("serve 를 걸었습니다: https://mac.tail1234.ts.net\n"));
        assert_eq!(app.args()[0], value!({ "confirm": true }));
        app.reply(APP_OPERATIONS.remote_serve, ok(value!({ "ok": false, "output": "serve config denied", "status": remote_status(value!({})) })));
        assert!(refused("remote serve --confirm").await.message.contains("tailscale serve 를 걸지 못했습니다: serve config denied"));
    });
}

#[test]
fn pair_는_코드와_폰에서_열_주소를_내고_reset_은_다른_연산으로_확인을_넘긴다() {
    rt::run(async {
        let app = App::start();
        app.reply(APP_OPERATIONS.remote_pair, ok(value!({ "code": "123456", "expiresAt": "2026-12-06T14:10:00Z", "url": "https://mac.tail1234.ts.net" })));
        let text = shown("remote pair").await;
        assert!(text.starts_with("연결 코드  123456\n"));
        assert!(text.contains("폰에서 https://mac.tail1234.ts.net 을 열고 이 코드를 넣으세요."));
        app.reply(APP_OPERATIONS.remote_pair_reset, ok(remote_status(value!({}))));
        assert!(shown("remote pair --reset --confirm").await.starts_with("폰 연결을 모두 끊었습니다.\n"));
        assert_eq!(app.sent(), [("remote.pair".to_owned(), value!({})), ("remote.pair.reset".to_owned(), value!({ "confirm": true }))]);
    });
}

#[test]
fn 모듈이_꺼진_서버면_켜는_명령을_안내한다() {
    rt::run(async {
        let app = App::start();
        app.reply(APP_OPERATIONS.remote_pair, Reply { status: Some(404), body: value!({ "ok": false }), ..Reply::default() });
        let outcome = cli(&["remote", "pair"]).await;
        assert_eq!(outcome.code, 1);
        assert!(outcome.stderr.contains("폰 원격 모듈이 꺼져 있거나 서버가 이 명령을 모릅니다 (remote.pair)"));
        assert!(outcome.stderr.contains("soguem server setup --module remote --confirm"));
    });
}
