use std::path::Path;

use jskit::Value;
use jskit::rt::run;
use xtask::workspace::{cargo, cargo_output, rust_folder};

const SCRIPTS: &str = "xtask";
const SHARED_PACKAGES: &[&str] = &["base64", "futures", "indexmap", "jiff", "serde", "serde_json", "unicode-normalization", "url", "uuid"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Workspace,
    Drivers,
    Registry,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dependency {
    pub name: String,
    pub origin: Origin,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crate {
    pub name: String,
    pub dependencies: Vec<Dependency>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerViolation {
    pub rule: String,
    pub from: String,
    pub to: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Shared,
    Tools,
    Server,
    Client,
}

impl Side {
    fn name(self) -> &'static str {
        match self {
            Side::Shared => "shared",
            Side::Tools => "tools",
            Side::Server => "server",
            Side::Client => "client",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runtime {
    Pure,
    Tools,
    Server,
    Ui,
    Shell,
    Native,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    Core(u8),
    Feature,
    App,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub side: Side,
    pub runtime: Runtime,
    pub layer: Layer,
}

pub fn place(name: &str) -> Option<Place> {
    let (side, runtime, layer) = match name {
        "soguem-tools" => (Side::Tools, Runtime::Tools, Layer::Core(0)),
        "soguem-cli" => (Side::Tools, Runtime::Tools, Layer::App),
        "server-data" => (Side::Server, Runtime::Server, Layer::Core(0)),
        "server-engine" => (Side::Server, Runtime::Server, Layer::Core(1)),
        "server-host" | "server-session" | "server-knowledge" => (Side::Server, Runtime::Server, Layer::Core(2)),
        "soguem-server" => (Side::Server, Runtime::Server, Layer::App),
        "ui-base" => (Side::Client, Runtime::Ui, Layer::Core(0)),
        "ui-kit" => (Side::Client, Runtime::Ui, Layer::Core(1)),
        "ui-session" => (Side::Client, Runtime::Ui, Layer::Core(2)),
        "soguem-ui" | "soguem-pwa" => (Side::Client, Runtime::Ui, Layer::App),
        "soguem-shell" => (Side::Client, Runtime::Shell, Layer::App),
        "meeting-audio" => (Side::Client, Runtime::Native, Layer::App),
        _ if name.starts_with("shared-") => (Side::Shared, Runtime::Pure, Layer::Core(0)),
        _ if name.starts_with("feature-") => (Side::Server, Runtime::Server, Layer::Feature),
        _ if name.starts_with("view-") => (Side::Client, Runtime::Ui, Layer::Feature),
        _ => return None,
    };
    Some(Place { side, runtime, layer })
}

fn drivers_rule(from: &str, a: Place, to: &str) -> Option<String> {
    match to {
        "jskit" | "zodlite" => None,
        "httpkit" => matches!(a.runtime, Runtime::Pure | Runtime::Ui).then(|| format!("{} 는 httpkit 을 보지 않는다", a.side.name())),
        "agent-protocol" => (a.side != Side::Shared).then(|| "drivers 의 계약은 shared 를 거쳐 본다".to_owned()),
        "agent-drivers" => match (a.side, a.layer) {
            (Side::Shared, _) => Some("shared 는 drivers 의 계약(protocol)과 카탈로그만 본다".to_owned()),
            (Side::Server, Layer::Core(0)) => Some(format!("{from} 는 drivers 를 보지 않는다")),
            (Side::Server, _) => None,
            _ => Some("drivers 는 서버와 shared 만 부른다".to_owned()),
        },
        _ => Some("서버는 drivers 를 입구로만 가져온다".to_owned()),
    }
}

fn workspace_rule(from: &str, a: Place, to: &str) -> Option<String> {
    let Some(b) = place(to) else { return Some("층 폴더 밖을 본다".to_owned()) };
    if b.side == Side::Shared {
        return None;
    }
    if a.side == Side::Shared {
        return Some("shared 는 shared 만 본다".to_owned());
    }
    if b.side == Side::Tools {
        return (!matches!(a.side, Side::Tools | Side::Server)).then(|| "tools 는 서버만 부른다".to_owned());
    }
    if a.side == Side::Tools {
        return Some("tools 는 tools 와 shared 만 본다".to_owned());
    }
    if a.side != b.side {
        return Some(format!("{} 가 {} 를 본다", a.side.name(), b.side.name()));
    }
    if a.runtime != b.runtime {
        return Some(format!("{:?} 코드가 {:?} 코드를 본다", a.runtime, b.runtime));
    }
    match (a.layer, b.layer) {
        (Layer::App, Layer::App) => Some(format!("{from} 가 {to} 를 본다 — 앱 층끼리는 서로 모른다")),
        (Layer::Feature, Layer::Feature) => Some(format!("feature {from} 가 feature {to} 를 본다")),
        (above, below) => (below > above).then(|| format!("{from} 가 위 층 {to} 를 본다")),
    }
}

pub fn layer_violations(crates: &[Crate]) -> Vec<LayerViolation> {
    let mut out = Vec::new();
    for member in crates.iter().filter(|member| member.name != SCRIPTS) {
        let mut fail = |rule: String, to: &str| out.push(LayerViolation { rule, from: member.name.clone(), to: to.to_owned() });
        let Some(a) = place(&member.name) else {
            fail("층에 자리가 없는 크레이트다".to_owned(), "tests/support/layers.rs 의 place");
            continue;
        };
        for Dependency { name, origin } in &member.dependencies {
            let rule = match origin {
                Origin::Workspace => workspace_rule(&member.name, a, name),
                Origin::Drivers => drivers_rule(&member.name, a, name),
                Origin::Registry => {
                    (a.side == Side::Shared && !SHARED_PACKAGES.contains(&name.as_str())).then(|| "shared 는 정해 둔 순수한 패키지만 가져온다".to_owned())
                }
            };
            if let Some(rule) = rule {
                fail(rule, name);
            }
        }
    }
    out
}

pub fn describe_violations(violations: &[LayerViolation]) -> String {
    violations.iter().map(|violation| format!("{}: {} → {}", violation.rule, violation.from, violation.to)).collect::<Vec<_>>().join("\n")
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn dependency(value: &Value, rust: &Path) -> Option<Dependency> {
    let origin = match value["path"].as_str() {
        Some(path) if Path::new(path).starts_with(rust.join("crates")) => Origin::Workspace,
        Some(path) if Path::new(path).starts_with(rust.join("vendor")) => Origin::Registry,
        Some(_) => Origin::Drivers,
        None if value["source"].as_str().is_some_and(|source| source.starts_with("git+")) => Origin::Drivers,
        None => Origin::Registry,
    };
    let called = if origin == Origin::Drivers { value["rename"].as_str() } else { None };
    let name = called.or(value["name"].as_str()).unwrap_or_default().to_owned();
    (value["kind"] != "dev").then_some(Dependency { name, origin })
}

pub fn workspace_crates() -> Vec<Crate> {
    let rust = rust_folder();
    let output = run(async {
        let mut command = cargo();
        command.args(["metadata", "--quiet", "--offline", "--no-deps", "--format-version", "1"]);
        cargo_output(command).await.unwrap()
    });
    assert!(output.status.success(), "cargo metadata 가 실패했습니다");
    let metadata: Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut crates: Vec<Crate> = list(&metadata["packages"])
        .iter()
        .map(|package| Crate {
            name: package["name"].as_str().unwrap().to_owned(),
            dependencies: list(&package["dependencies"]).iter().filter_map(|value| dependency(value, &rust)).collect(),
        })
        .collect();
    crates.sort_by(|a, b| a.name.cmp(&b.name));
    let from_drivers = crates.iter().flat_map(|member| &member.dependencies).any(|link| link.origin == Origin::Drivers);
    assert!(from_drivers, "드라이버 레포에서 온 의존을 알아보지 못했습니다");
    crates
}
