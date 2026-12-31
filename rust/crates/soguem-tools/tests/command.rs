mod support;

use indexmap::{IndexMap, IndexSet};
use soguem_tools::core::command::{BoundArgs, CommandDef, Ctx, FlagSpec, FlagType, assert_confirmed, bind_args, parse_argv, pass_args};
use soguem_tools::core::errors::{DryRunAbort, UsageError, wt_error_of};
use soguem_tools::core::globals::global_flags;
use soguem_tools::core::io::MemoryIOInput;
use support::{args, test_ctx};

fn parse(argv: &[&str]) -> BoundArgs {
    parse_argv(&args(argv), &IndexMap::new(), None)
}

fn aliases(pairs: &[(&str, &str)]) -> IndexMap<String, String> {
    pairs.iter().map(|&(short, name)| (short.to_owned(), name.to_owned())).collect()
}

fn text(bound: &BoundArgs, name: &str) -> Option<String> {
    bound.flags.str(name).unwrap()
}

#[test]
fn 위치_인자와_플래그를_분리한다() {
    let bound = parse(&["conf", "get", "123456", "--format", "json"]);
    assert_eq!(bound.positional, ["conf", "get", "123456"]);
    assert_eq!(text(&bound, "format").as_deref(), Some("json"));
}

#[test]
fn key_value_형태를_지원한다() {
    let bound = parse(&["--jql=project = ABC", "--limit=20"]);
    assert_eq!(text(&bound, "jql").as_deref(), Some("project = ABC"));
    assert_eq!(bound.flags.num("limit").unwrap(), Some(20.0));
}

#[test]
fn 값_없는_플래그는_boolean_true() {
    let bound = parse(&["--confirm"]);
    assert!(bound.flags.bool("confirm").unwrap());
    assert!(!bound.flags.bool("missing").unwrap());
}

#[test]
fn no_xxx_는_false() {
    assert!(!parse(&["--no-spool"]).flags.bool_or("spool", true).unwrap());
}

#[test]
fn 별칭을_정규화한다() {
    let bound = parse_argv(&args(&["-n", "5", "-f", "md"]), &aliases(&[("n", "limit"), ("f", "format")]), None);
    assert_eq!(bound.flags.num("limit").unwrap(), Some(5.0));
    assert_eq!(text(&bound, "format").as_deref(), Some("md"));
}

#[test]
fn 리스트_플래그는_쉼표와_반복_지정을_모두_받는다() {
    let bound = parse(&["--fields", "key,summary", "--fields", "status"]);
    assert_eq!(bound.flags.list("fields").unwrap().unwrap(), ["key", "summary", "status"]);
}

#[test]
fn 이중_하이픈_이후는_전부_위치_인자() {
    let bound = parse(&["search", "--", "--not-a-flag"]);
    assert_eq!(bound.positional, ["search", "--not-a-flag"]);
    assert!(!bound.flags.has("not-a-flag").unwrap());
}

#[test]
fn 음수는_플래그로_오해하지_않는다() {
    assert_eq!(parse(&["-5"]).positional, ["-5"]);
}

#[test]
fn 플래그_뒤에_다른_플래그가_오면_boolean으로_처리한다() {
    let bound = parse(&["--dry-run", "--format", "json"]);
    assert!(bound.flags.bool("dry-run").unwrap());
    assert_eq!(text(&bound, "format").as_deref(), Some("json"));
}

#[test]
fn 값을_받지_않는다고_알려_준_플래그는_뒤_토큰을_먹지_않는다() {
    let argv = args(&["knowledge", "search", "--fresh", "KEY", "1:2", "--source", "raw", "-q", "tail"]);
    let quiet = aliases(&[("q", "quiet")]);
    let loose = parse_argv(&argv, &quiet, None);
    assert_eq!(loose.positional, ["knowledge", "search", "1:2"]);
    assert_eq!(text(&loose, "fresh").as_deref(), Some("KEY"));

    let booleans: IndexSet<String> = args(&["fresh", "quiet"]).into_iter().collect();
    let strict = parse_argv(&argv, &quiet, Some(&booleans));
    assert_eq!(strict.positional, ["knowledge", "search", "KEY", "1:2", "tail"]);
    assert!(strict.flags.bool("fresh").unwrap());
    assert!(strict.flags.bool("quiet").unwrap());
    assert_eq!(text(&strict, "source").as_deref(), Some("raw"));
}

fn cmd() -> CommandDef {
    CommandDef::new("list", "", "soguem work list [--state …]", |_| async { Ok(()) }).flags(vec![
        FlagSpec::list("state", "").choices(&["pending", "done"]),
        FlagSpec::string("project", "").alias("p"),
        FlagSpec::boolean("all", ""),
        FlagSpec::number("days", ""),
        FlagSpec::boolean("no-resolve", ""),
    ])
}

fn bind_to(argv: &[&str], target: &CommandDef) -> jskit::Result<BoundArgs> {
    bind_args(target, &args(&[&["work", "list"], argv].concat()), &global_flags(), "work list")
}

fn bind(argv: &[&str]) -> BoundArgs {
    bind_to(argv, &cmd()).unwrap()
}

fn usage_error_of(argv: &[&str], target: &CommandDef) -> jskit::Error {
    let error = bind_to(argv, target).expect_err("UsageError 가 나야 한다");
    assert!(error.is::<UsageError>());
    error
}

fn usage_message(argv: &[&str]) -> String {
    usage_error_of(argv, &cmd()).message().to_string()
}

#[test]
fn 모르는_플래그는_커맨드가_돌기_전에_끊고_가까운_이름을_권한다() {
    let error = usage_error_of(&["--stat", "done"], &cmd());
    assert_eq!(error.message(), "work list에 없는 플래그: --stat");
    let face = wt_error_of(&error).unwrap();
    assert!(face.hint.as_ref().unwrap().contains("--state 를 뜻했나요?"));
    assert_eq!(face.exit_code, 2);
}

#[test]
fn 커맨드의_별칭을_이름으로_푼다() {
    assert_eq!(text(&bind(&["-p", "login"]), "project").as_deref(), Some("login"));
}

#[test]
fn 불린_플래그는_뒤_토큰을_먹지_않는다() {
    let bound = bind(&["--all", "extra"]);
    assert_eq!(bound.positional, ["work", "list", "extra"]);
    assert!(bound.flags.bool("all").unwrap());
}

#[test]
fn 값을_받는_플래그에_값이_없으면_끊는다_예전엔_글자_그대로_true_가_들어갔다() {
    assert_eq!(usage_message(&["--project", "--all"]), "--project 에 값이 없습니다.");
}

#[test]
fn 숫자_선택지_필수를_거른다() {
    assert_eq!(usage_message(&["--days", "three"]), "--days에는 숫자가 필요합니다: three");
    assert_eq!(usage_message(&["--state", "pending,running"]), "알 수 없는 --state: running");
    let required = cmd().flags(vec![FlagSpec::string("time", "").required()]);
    assert_eq!(usage_error_of(&[], &required).message(), "--time 값이 필요합니다.");
}

#[test]
fn no_로_선언한_플래그와_전역_플래그를_받는다() {
    let bound = bind(&["--no-resolve", "-q", "-f", "json"]);
    assert!(!bound.flags.bool_or("resolve", true).unwrap());
    assert!(!bound.flags.bool("no-resolve").unwrap());
    assert!(bound.flags.bool("quiet").unwrap());
    assert_eq!(text(&bound, "format").as_deref(), Some("json"));
}

#[test]
fn 커맨드가_같은_이름을_선언하면_커맨드_것이_이긴다_전역_format_의_선택지에_걸리지_않는다() {
    let image = cmd().flags(vec![FlagSpec::new(FlagType::String, "format", "png | svg")]);
    assert_eq!(text(&bind_to(&["--format", "svg"], &image).unwrap(), "format").as_deref(), Some("svg"));
}

#[test]
fn 선언하지_않은_이름을_읽으면_버그로_던진다() {
    let error = bind(&[]).flags.str("source").unwrap_err();
    assert!(error.message().contains("커맨드가 선언하지 않은 플래그를 읽었습니다: --source"));
}

#[test]
fn 이름_뒤의_토큰을_순서_그대로_넘기고_confirm_dry_run_q_만_뗀다() {
    let argv = args(&["-q", "wiki", "extract", "doc.pdf", "--dir", "./src", "--confirm", "--format", "json"]);
    let bound = pass_args(&argv, &["wiki", "extract"], &global_flags());
    assert_eq!(bound.positional, ["doc.pdf", "--dir", "./src", "--format", "json"]);
    assert_eq!(["confirm", "quiet", "dry-run"].map(|name| bound.flags.bool(name).unwrap()), [true, true, false]);
    assert_eq!(text(&bound, "format"), None);
}

fn ctx(confirm: bool, dry_run: bool) -> Ctx {
    Ctx { confirm, dry_run, ..test_ctx(&[], MemoryIOInput::default()).ctx }
}

#[test]
fn confirm_없으면_dry_run_abort를_던진다() {
    assert!(assert_confirmed(&ctx(false, false), "이슈 생성", None).unwrap_err().is::<DryRunAbort>());
}

#[test]
fn confirm_이_있으면_통과한다() {
    assert!(assert_confirmed(&ctx(true, false), "이슈 생성", None).is_ok());
}

#[test]
fn dry_run_은_confirm_을_이긴다() {
    assert!(assert_confirmed(&ctx(true, true), "이슈 생성", None).unwrap_err().is::<DryRunAbort>());
}

#[test]
fn 중단_메시지에_미리보기가_포함된다() {
    let error = assert_confirmed(&ctx(false, false), "이슈 생성", Some(r#"{"summary":"버그"}"#)).unwrap_err();
    assert!(error.is::<DryRunAbort>());
    assert!(error.message().contains(r#"{"summary":"버그"}"#));
    assert_eq!(wt_error_of(&error).unwrap().exit_code, 0);
}
