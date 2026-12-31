use std::cell::Cell;
use std::io::ErrorKind;
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use jskit::rt::LocalFuture;
use jskit::{Map, Result, Value, bail, err, num, re, regex::RegexExt, string_enum, text};

use super::errors::{dry_run_abort, fs_error, usage_error};
use super::io::{CliIO, decode_text};
use super::output::OutputOptions;
use super::paths::{home_dir, resolve_path};

string_enum! {
    pub enum FlagType {
        String = "string",
        Boolean = "boolean",
        Number = "number",
        List = "list",
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlagSpec {
    pub name: String,
    pub r#type: FlagType,
    pub description: String,
    pub alias: Option<String>,
    pub default: Option<String>,
    pub required: bool,
    pub choices: Option<Vec<String>>,
}

impl FlagSpec {
    pub fn new(r#type: FlagType, name: &str, description: &str) -> Self {
        FlagSpec { name: name.to_owned(), r#type, description: description.to_owned(), alias: None, default: None, required: false, choices: None }
    }

    pub fn string(name: &str, description: &str) -> Self {
        Self::new(FlagType::String, name, description)
    }

    pub fn boolean(name: &str, description: &str) -> Self {
        Self::new(FlagType::Boolean, name, description)
    }

    pub fn number(name: &str, description: &str) -> Self {
        Self::new(FlagType::Number, name, description)
    }

    pub fn list(name: &str, description: &str) -> Self {
        Self::new(FlagType::List, name, description)
    }

    pub fn alias(mut self, alias: &str) -> Self {
        self.alias = Some(alias.to_owned());
        self
    }

    pub fn default_value(mut self, value: &str) -> Self {
        self.default = Some(value.to_owned());
        self
    }

    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    pub fn choices<T: ToString>(mut self, choices: &[T]) -> Self {
        self.choices = Some(choices.iter().map(ToString::to_string).collect());
        self
    }
}

pub struct Ctx {
    pub positional: Vec<String>,
    pub flags: Flags,
    pub out: OutputOptions,
    pub confirm: bool,
    pub dry_run: bool,
    pub io: Rc<dyn CliIO>,
    pub exit_code: Cell<Option<i32>>,
}

pub fn confirmed(ctx: &Ctx) -> bool {
    ctx.confirm && !ctx.dry_run
}

pub fn given<const N: usize>(entries: [(&str, Option<Value>); N]) -> Value {
    Value::Object(entries.into_iter().filter_map(|(key, value)| Some((key.to_owned(), value?))).collect())
}

pub fn assert_confirmed(ctx: &Ctx, action: &str, preview: Option<&str>) -> Result<()> {
    if confirmed(ctx) {
        return Ok(());
    }
    let preview = preview.filter(|text| !text.is_empty()).map(|text| format!("\n\n{text}")).unwrap_or_default();
    Err(dry_run_abort(&format!("dry-run: {action}{preview}\n\n실제로 실행하려면 --confirm 을 붙이세요.")))
}

pub async fn read_body(ctx: &Ctx, flag: &str, file_flag: Option<&str>) -> Result<Option<String>> {
    if let Some(inline) = ctx.flags.str(flag)? {
        return Ok(Some(inline));
    }
    let default_flag = format!("{flag}-file");
    if let Some(file) = ctx.flags.str(file_flag.unwrap_or(&default_flag))?.filter(|file| !file.is_empty()) {
        let read = tokio::fs::read(&file).await;
        return read.map(|bytes| Some(decode_text(&bytes))).map_err(|error| match error.kind() {
            ErrorKind::IsADirectory => err!("Directories cannot be read like files"),
            _ => fs_error(&error, "open", &file),
        });
    }
    if ctx.flags.bool("stdin")? {
        return Ok(Some(text::trim(&ctx.io.stdin().await?).to_owned()));
    }
    Ok(None)
}

pub fn absolute_path(path: &str) -> Result<String> {
    resolve_path(&shared_base::tilde_expanded(path, &home_dir()))
}

pub type CommandRun = Rc<dyn Fn(Rc<Ctx>) -> LocalFuture<Result<()>>>;

#[derive(Clone)]
pub struct CommandDef {
    pub name: String,
    pub summary: String,
    pub usage: String,
    pub details: Option<String>,
    pub flags: Vec<FlagSpec>,
    pub examples: Vec<String>,
    pub mutating: bool,
    pub writes_app: bool,
    pub passthrough: bool,
    pub tool: Option<ToolFace>,
    pub run: CommandRun,
}

impl CommandDef {
    pub fn new<F: Future<Output = Result<()>> + 'static>(name: &str, summary: &str, usage: &str, run: impl Fn(Rc<Ctx>) -> F + 'static) -> Self {
        CommandDef {
            name: name.to_owned(),
            summary: summary.to_owned(),
            usage: usage.to_owned(),
            details: None,
            flags: Vec::new(),
            examples: Vec::new(),
            mutating: false,
            writes_app: false,
            passthrough: false,
            tool: None,
            run: Rc::new(move |ctx| jskit::rt::boxed(run(ctx))),
        }
    }

    pub fn details(mut self, details: &str) -> Self {
        self.details = Some(details.to_owned());
        self
    }

    pub fn flags(mut self, flags: Vec<FlagSpec>) -> Self {
        self.flags = flags;
        self
    }

    pub fn examples(mut self, examples: &[&str]) -> Self {
        self.examples = examples.iter().map(|example| (*example).to_owned()).collect();
        self
    }

    pub fn mutating(mut self) -> Self {
        self.mutating = true;
        self
    }

    pub fn writes_app(mut self) -> Self {
        self.writes_app = true;
        self
    }

    pub fn passthrough(mut self) -> Self {
        self.passthrough = true;
        self
    }

    pub fn tool(mut self, tool: ToolFace) -> Self {
        self.tool = Some(tool);
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolFace {
    pub name: String,
    pub description: String,
    pub args: Vec<ToolArg>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolArg {
    pub name: String,
    pub flag: Option<String>,
    pub description: Option<String>,
    pub required: bool,
    pub schema: Option<Map<String, Value>>,
}

impl ToolArg {
    pub fn new(name: &str) -> Self {
        ToolArg { name: name.to_owned(), ..ToolArg::default() }
    }

    pub fn flag(mut self, flag: &str) -> Self {
        self.flag = Some(flag.to_owned());
        self
    }

    pub fn description(mut self, description: &str) -> Self {
        self.description = Some(description.to_owned());
        self
    }

    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    pub fn schema(mut self, entries: &[(&str, Value)]) -> Self {
        self.schema = Some(entries.iter().map(|(key, value)| ((*key).to_owned(), value.clone())).collect());
        self
    }
}

#[derive(Clone)]
pub struct NamespaceDef {
    pub name: String,
    pub summary: String,
    pub commands: Vec<CommandDef>,
}

pub fn flags_of(cmd: &CommandDef, globals: &[FlagSpec]) -> Vec<FlagSpec> {
    let own = &cmd.flags;
    own.iter().chain(globals.iter().filter(|flag| !own.iter().any(|mine| mine.name == flag.name))).cloned().collect()
}

fn keys_of(flag: &FlagSpec) -> Vec<String> {
    match flag.name.strip_prefix("no-") {
        Some(rest) => vec![flag.name.clone(), rest.to_owned()],
        None => vec![flag.name.clone()],
    }
}

pub fn aliases_of(specs: &[FlagSpec]) -> IndexMap<String, String> {
    specs.iter().filter_map(|flag| Some((flag.alias.clone()?, flag.name.clone()))).collect()
}

pub fn booleans_of(specs: &[FlagSpec]) -> IndexSet<String> {
    specs.iter().filter(|flag| flag.r#type == FlagType::Boolean).flat_map(keys_of).collect()
}

#[derive(Clone, Debug)]
pub struct BoundArgs {
    pub positional: Vec<String>,
    pub flags: Flags,
}

fn dashed(keys: &[String], glue: &str) -> String {
    keys.iter().map(|key| format!("--{key}")).collect::<Vec<_>>().join(glue)
}

pub fn bind_args(cmd: &CommandDef, argv: &[String], globals: &[FlagSpec], place: &str) -> Result<BoundArgs> {
    let specs = flags_of(cmd, globals);
    let parsed = parse_argv(argv, &aliases_of(&specs), Some(&booleans_of(&specs)));
    let by_key: IndexSet<String> = specs.iter().flat_map(keys_of).collect();
    let help = format!("`soguem {place} --help`");

    let unknown: Vec<String> = parsed.flags.keys().into_iter().filter(|key| !by_key.contains(key)).collect();
    if !unknown.is_empty() {
        let guesses: Vec<String> = unknown.iter().filter_map(|key| nearest(key, &by_key)).collect();
        let guess = if guesses.is_empty() { String::new() } else { format!("{} 를 뜻했나요? ", dashed(&guesses, ", ")) };
        return Err(usage_error(&format!("{place}에 없는 플래그: {}", dashed(&unknown, " ")), Some(&format!("{guess}받는 플래그는 {help}"))));
    }
    for flag in &specs {
        let mut key = None;
        for candidate in keys_of(flag) {
            if parsed.flags.has(&candidate)? {
                key = Some(candidate);
                break;
            }
        }
        let Some(key) = key else {
            if flag.required {
                return Err(usage_error(&format!("--{} 값이 필요합니다.", flag.name), Some(&format!("사용법: {}", cmd.usage))));
            }
            continue;
        };
        if flag.r#type == FlagType::Boolean {
            continue;
        }
        if parsed.flags.bare(&key)? {
            return Err(usage_error(
                &format!("--{} 에 값이 없습니다.", flag.name),
                Some(&format!("값이 `-` 로 시작하면 --{}=<값> 으로 붙여 쓰세요. 사용법: {}", flag.name, cmd.usage)),
            ));
        }
        let values =
            if flag.r#type == FlagType::List { parsed.flags.list(&key)?.unwrap_or_default() } else { vec![parsed.flags.str(&key)?.unwrap_or_default()] };
        for value in values.iter().filter(|value| !value.is_empty()) {
            if flag.r#type == FlagType::Number && !num::parse(value).is_finite() {
                return Err(usage_error(&format!("--{}에는 숫자가 필요합니다: {value}", flag.name), None));
            }
            if let Some(choices) = &flag.choices {
                assert_choice(&flag.name, value, choices)?;
            }
        }
    }
    let declared = by_key.into_iter().chain(specs.iter().map(|flag| format!("no-{}", flag.name))).collect();
    Ok(BoundArgs { positional: parsed.positional, flags: parsed.flags.declare(declared) })
}

fn passthrough_global(token: &str) -> Option<&'static str> {
    match token {
        "--confirm" => Some("confirm"),
        "--dry-run" => Some("dry-run"),
        "--quiet" | "-q" => Some("quiet"),
        _ => None,
    }
}

pub fn pass_args(argv: &[String], names: &[&str], globals: &[FlagSpec]) -> BoundArgs {
    let mut map: IndexMap<String, Vec<String>> = IndexMap::new();
    let mut rest = Vec::new();
    let mut matched = 0;
    for token in argv {
        if let Some(global) = passthrough_global(token) {
            map.insert(global.to_owned(), vec!["true".to_owned()]);
        } else if matched < names.len() {
            matched += usize::from(token == names[matched]);
        } else {
            rest.push(token.clone());
        }
    }
    let bare = map.keys().cloned().collect();
    BoundArgs { positional: rest, flags: Flags::new(map, bare, Some(globals.iter().flat_map(keys_of).collect())) }
}

fn nearest(key: &str, names: &IndexSet<String>) -> Option<String> {
    let mut best: Option<(&String, usize)> = None;
    for name in names {
        let distance = edit_distance(key, name);
        if distance <= 2 && best.is_none_or(|(_, least)| distance < least) {
            best = Some((name, distance));
        }
    }
    best.map(|(name, _)| name.clone())
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<u16> = a.encode_utf16().collect();
    let b: Vec<u16> = b.encode_utf16().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut previous = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let current = row[j];
            row[j] = (row[j] + 1).min(row[j - 1] + 1).min(previous + usize::from(a[i - 1] != b[j - 1]));
            previous = current;
        }
    }
    row[b.len()]
}

#[derive(Clone, Debug, Default)]
pub struct Flags {
    map: IndexMap<String, Vec<String>>,
    bare_keys: IndexSet<String>,
    declared: Option<IndexSet<String>>,
}

impl Flags {
    pub fn new(map: IndexMap<String, Vec<String>>, bare_keys: IndexSet<String>, declared: Option<IndexSet<String>>) -> Self {
        Flags { map, bare_keys, declared }
    }

    pub fn declare(&self, names: IndexSet<String>) -> Flags {
        Flags { declared: Some(names), ..self.clone() }
    }

    fn check(&self, name: &str) -> Result<()> {
        if self.declared.as_ref().is_some_and(|declared| !declared.contains(name)) {
            bail!("커맨드가 선언하지 않은 플래그를 읽었습니다: --{name} — 커맨드의 flags 에 선언하세요");
        }
        Ok(())
    }

    pub fn has(&self, name: &str) -> Result<bool> {
        self.check(name)?;
        Ok(self.map.contains_key(name))
    }

    pub fn bare(&self, name: &str) -> Result<bool> {
        self.check(name)?;
        Ok(self.bare_keys.contains(name))
    }

    pub fn str(&self, name: &str) -> Result<Option<String>> {
        self.check(name)?;
        Ok(self.map.get(name).and_then(|values| values.last()).filter(|value| !value.is_empty()).cloned())
    }

    pub fn require(&self, name: &str, hint: Option<&str>) -> Result<String> {
        self.str(name)?.ok_or_else(|| usage_error(&format!("--{name} 값이 필요합니다."), hint))
    }

    pub fn bool(&self, name: &str) -> Result<bool> {
        self.bool_or(name, false)
    }

    pub fn bool_or(&self, name: &str, fallback: bool) -> Result<bool> {
        if !self.has(name)? {
            return Ok(fallback);
        }
        Ok(self.str(name)?.as_deref() != Some("false"))
    }

    pub fn num(&self, name: &str) -> Result<Option<f64>> {
        let Some(value) = self.str(name)? else { return Ok(None) };
        let parsed = num::parse(&value);
        if !parsed.is_finite() {
            return Err(usage_error(&format!("--{name}에는 숫자가 필요합니다: {value}"), None));
        }
        Ok(Some(parsed))
    }

    pub fn choice<T: ToString>(&self, name: &str, allowed: &[T]) -> Result<Option<String>> {
        let value = self.str(name)?;
        if let Some(value) = &value {
            assert_choice(name, value, allowed)?;
        }
        Ok(value)
    }

    pub fn choices<T: ToString>(&self, name: &str, allowed: &[T]) -> Result<Option<Vec<String>>> {
        let values = self.list(name)?;
        for value in values.iter().flatten() {
            assert_choice(name, value, allowed)?;
        }
        Ok(values)
    }

    pub fn values(&self, name: &str) -> Result<Option<Vec<String>>> {
        self.check(name)?;
        Ok(self.map.get(name).map(|values| filled(values.iter().map(String::as_str))).filter(|values| !values.is_empty()))
    }

    pub fn list(&self, name: &str) -> Result<Option<Vec<String>>> {
        self.check(name)?;
        Ok(self.map.get(name).map(|values| filled(values.iter().flat_map(|value| value.split(',')))).filter(|values| !values.is_empty()))
    }

    pub fn keys(&self) -> Vec<String> {
        self.map.keys().cloned().collect()
    }
}

fn filled<'a>(values: impl Iterator<Item = &'a str>) -> Vec<String> {
    values.map(text::trim).filter(|value| !value.is_empty()).map(str::to_owned).collect()
}

fn assert_choice<T: ToString>(name: &str, value: &str, allowed: &[T]) -> Result<()> {
    let allowed: Vec<String> = allowed.iter().map(ToString::to_string).collect();
    if allowed.iter().any(|one| one == value) {
        return Ok(());
    }
    Err(usage_error(&format!("알 수 없는 --{name}: {value}"), Some(&format!("{} 중에서 고르세요.", allowed.join(", ")))))
}

pub fn parse_argv(argv: &[String], aliases: &IndexMap<String, String>, booleans: Option<&IndexSet<String>>) -> BoundArgs {
    let normalize = |key: &str| aliases.get(key).cloned().unwrap_or_else(|| key.to_owned());
    let mut positional = Vec::new();
    let mut map: IndexMap<String, Vec<String>> = IndexMap::new();
    let mut bare: IndexSet<String> = IndexSet::new();
    let mut only_positional = false;
    let mut index = 0;

    while index < argv.len() {
        let token = argv[index].as_str();
        index += 1;

        if only_positional {
            positional.push(token.to_owned());
            continue;
        }
        if token == "--" {
            only_positional = true;
            continue;
        }

        let key = if let Some(raw) = token.strip_prefix("--") {
            if let Some((key, value)) = raw.split_once('=') {
                map.entry(normalize(key)).or_default().push(value.to_owned());
                continue;
            }
            if let Some(key) = raw.strip_prefix("no-") {
                map.entry(normalize(key)).or_default().push("false".to_owned());
                continue;
            }
            normalize(raw)
        } else if token.starts_with('-') && token.len() > 1 && !token.as_bytes()[1].is_ascii_digit() {
            normalize(&token[1..])
        } else {
            positional.push(token.to_owned());
            continue;
        };

        match argv.get(index) {
            Some(next) if !re!(r"^-{1,2}[A-Za-z]").test(next) && !booleans.is_some_and(|names| names.contains(&key)) => {
                map.entry(key).or_default().push(next.clone());
                index += 1;
            }
            _ => {
                map.entry(key.clone()).or_default().push("true".to_owned());
                bare.insert(key);
            }
        }
    }

    BoundArgs { positional, flags: Flags::new(map, bare, None) }
}

pub fn render_flag(flag: &FlagSpec) -> String {
    let filled = |text: &Option<String>| text.clone().filter(|text| !text.is_empty());
    let alias = filled(&flag.alias).map(|alias| format!("-{alias}, ")).unwrap_or_default();
    let kind = match (&flag.r#type, &flag.choices) {
        (FlagType::Boolean, _) => String::new(),
        (_, Some(choices)) => format!(" <{}>", choices.join("|")),
        (kind, None) => format!(" <{kind}>"),
    };
    let default = filled(&flag.default).map(|value| format!(" (기본: {value})")).unwrap_or_default();
    let required = if flag.required { " [필수]" } else { "" };
    format!("  {alias}--{}{kind}{required}  {}{default}", flag.name, flag.description)
}

pub fn render_command_help(ns: &NamespaceDef, cmd: &CommandDef) -> String {
    let mut lines = vec![cmd.usage.clone(), String::new(), cmd.summary.clone()];
    let mut part = |texts: Vec<String>| {
        lines.push(String::new());
        lines.extend(texts);
    };
    if let Some(details) = cmd.details.as_ref().filter(|details| !details.is_empty()) {
        part(vec![details.clone()]);
    }
    if cmd.mutating {
        part(vec!["⚠ 외부에 영향을 주거나 되돌릴 수 없는 커맨드입니다. 기본은 dry-run이며 --confirm이 있어야 실제로 실행됩니다.".to_owned()]);
    } else if cmd.writes_app {
        part(vec!["soguem 앱의 데이터를 바꿉니다. 밖으로 나가지 않아 바로 실행됩니다.".to_owned()]);
    }
    if !cmd.flags.is_empty() {
        part(std::iter::once("플래그:".to_owned()).chain(cmd.flags.iter().map(render_flag)).collect());
    }
    if !cmd.examples.is_empty() {
        part(std::iter::once("예시:".to_owned()).chain(cmd.examples.iter().map(|example| format!("  {example}"))).collect());
    }
    part(vec![format!("공통 플래그는 `soguem --help` 참고. (네임스페이스: {})", ns.name)]);
    lines.join("\n")
}

pub fn render_namespace_help(ns: &NamespaceDef) -> String {
    let width = ns.commands.iter().map(|cmd| text::len(&cmd.name)).max().unwrap_or(0);
    let rows: Vec<String> = ns.commands.iter().map(|cmd| format!("  {}  {}", text::pad_end(&cmd.name, width, ' '), cmd.summary)).collect();
    format!("soguem {} — {}\n\n커맨드:\n{}\n\n상세: soguem {} <command> --help", ns.name, ns.summary, rows.join("\n"), ns.name)
}
