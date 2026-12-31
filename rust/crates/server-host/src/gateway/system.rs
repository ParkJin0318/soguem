use std::rc::Rc;
use std::sync::LazyLock;

use indexmap::IndexMap;
use jskit::regex::{Regex, js};
use jskit::{Result, text};
use server_data::{run_doctor, support_directory, sys};
use server_engine::agent_user_scopes;
use shared_protocol::{CliCall, NoArgs, WtError};
use soguem_tools::{
    DOCTOR_GROUPS, DOCTOR_SHELL_ENV, DoctorArgs, DoctorCheck, DoctorStatus, SYSTEM_OPERATIONS as OPS, VoiceSkill, doctor_env_snapshot, process_env,
};
use zodlite::{object, record, shape, string};

use super::gateway::Gateway;
use crate::host::app_host::AppHost;

const SHELL_HINT: &str = "서버는 launchd 가 띄워 셸의 env 를 물려받지 않습니다 — 커맨드는 서버의 값으로 돕니다. 서버에 주려면 `launchctl setenv <이름> <값>` 뒤 `soguem server restart --confirm` 하세요(launchctl setenv 는 재부팅하면 사라집니다).";

pub fn register(gateway: &Gateway, host: &Rc<AppHost>, packs_root: &str) -> Result<()> {
    let (own, packs_root) = (Rc::downgrade(host), packs_root.to_owned());
    gateway.op(OPS.voice, object(shape! {}), async move |_: NoArgs, _: CliCall| {
        let skill = own.upgrade().map(|host| text::trim(&host.settings().voice_skill).to_owned()).filter(|skill| !skill.is_empty());
        let path = skill.as_deref().and_then(|skill| voice_skill_path(skill, None, &packs_root));
        Ok(VoiceSkill { skill, path })
    })?;

    let doctor = object(shape! { "group": string().optional(), "shell": record(string()).optional() });
    gateway.op(OPS.doctor, doctor, async |DoctorArgs { group, shell }: DoctorArgs, _: CliCall| {
        let group = group.filter(|group| !group.is_empty());
        if let Some(group) = group.as_deref().filter(|group| !DOCTOR_GROUPS.contains(group)) {
            let hint = format!("{} 중 하나입니다.", DOCTOR_GROUPS.join(", "));
            return Err(WtError::new(format!("알 수 없는 검사 그룹: {group}"), Some(&hint)).into());
        }
        let checks = run_doctor(group.as_deref()).await.into_iter().map(|check| DoctorCheck {
            name: check.name,
            status: DoctorStatus::parse(check.status.as_str()).expect("the same four states"),
            detail: check.detail,
            hint: check.hint,
        });
        Ok([server_check()].into_iter().chain(shell.map(|shell| shell_check(&shell, None))).chain(checks).collect::<Vec<_>>())
    })
}

pub fn shell_check(shell: &IndexMap<String, String>, env: Option<&IndexMap<String, String>>) -> DoctorCheck {
    let ours = env.map_or_else(|| doctor_env_snapshot(&process_env()), doctor_env_snapshot);
    let check = |status, detail: String, hint: Option<&str>| DoctorCheck { name: "env.shell".to_owned(), status, detail, hint: hint.map(str::to_owned) };
    let known = |name: &str| DOCTOR_SHELL_ENV.iter().any(|entry| entry.names[0] == name);
    let compared: Vec<(&String, &String)> = shell.iter().filter(|(name, _)| known(name)).collect();
    if compared.is_empty() {
        return check(DoctorStatus::Ok, "셸에 건 프록시·CA env 가 없습니다".to_owned(), None);
    }
    let told: Vec<String> = compared
        .iter()
        .filter_map(|(name, theirs)| match ours.get(*name) {
            None => Some(format!("{name} 셸에만 있음")),
            Some(own) if own != *theirs => Some(format!("{name} 셸 {} · 서버 {}", masked(theirs), masked(own))),
            Some(_) => None,
        })
        .collect();
    if told.is_empty() {
        let names = compared.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(", ");
        return check(DoctorStatus::Ok, format!("셸과 서버가 같습니다 ({names})"), None);
    }
    check(DoctorStatus::Warn, told.join(", "), Some(SHELL_HINT))
}

fn masked(value: &str) -> String {
    static ACCOUNT: LazyLock<Regex> = LazyLock::new(|| js(r"\/\/[^/@\s]+@", ""));
    ACCOUNT.replacen(value, 1, "//***@").into_owned()
}

pub fn voice_skill_path(skill: &str, home: Option<&str>, packs_root: &str) -> Option<String> {
    let candidates = match skill.split_once(':') {
        None => {
            let home = home.map_or_else(sys::homedir, str::to_owned);
            agent_user_scopes(&home, None).iter().map(|scope| sys::join(&[&scope.root, "skills", skill])).collect()
        }
        Some((pack, name)) => vec![sys::join(&[packs_root, pack, "skills", name])],
    };
    candidates.into_iter().find(|directory| sys::exists(&sys::join(&[directory, "SKILL.md"])))
}

fn server_check() -> DoctorCheck {
    DoctorCheck { name: "server".to_owned(), status: DoctorStatus::Ok, detail: format!("pid {} · {}", std::process::id(), support_directory()), hint: None }
}
