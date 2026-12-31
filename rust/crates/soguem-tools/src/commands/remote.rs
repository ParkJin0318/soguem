use std::rc::Rc;

use jskit::{Result, Value, value};

use crate::app::client::{call_app, is_unknown_operation, reply_of};
use crate::app::format::local_time;
use crate::app::protocol::{APP_OPERATIONS, AppRemotePair, AppRemoteServe, AppRemoteStatus};
use crate::core::command::{CommandDef, Ctx, FlagSpec, NamespaceDef, confirmed};
use crate::core::errors::wt_error;
use crate::core::output::{Renderable, emit};

const ENABLE_HINT: &str = "앱이 없는 맥은 soguem server setup --module remote --confirm 로 폰 원격 모듈을 켭니다. 앱이 있으면 설정의 「폰 원격」에서 켭니다.";

async fn call_remote(operation: &str, args: Value) -> Result<Value> {
    call_app(operation, &args).await.map_err(|error| {
        if is_unknown_operation(&error) {
            wt_error(&format!("폰 원격 모듈이 꺼져 있거나 서버가 이 명령을 모릅니다 ({operation})"), Some(ENABLE_HINT))
        } else {
            error
        }
    })
}

fn tail(error: Option<&String>) -> String {
    error.map(|error| format!(" — {error}")).unwrap_or_default()
}

fn joined(entries: impl Iterator<Item = String>, empty: &str) -> String {
    let entries: Vec<String> = entries.collect();
    if entries.is_empty() { empty.to_owned() } else { entries.join(", ") }
}

fn status_text(value: &AppRemoteStatus) -> String {
    let tailnet = &value.tailscale;
    let listener = if value.listening { format!("127.0.0.1:{}", value.port) } else { format!("닫힘{}", tail(value.error.as_ref())) };
    let account = if !tailnet.installed {
        "설치 안 됨".to_owned()
    } else if !tailnet.logged_in {
        format!("로그인 안 됨{}", tail(tailnet.error.as_ref()))
    } else {
        format!("{}{}", tailnet.dns_name.as_deref().unwrap_or("(이름 없음)"), if tailnet.https_enabled { "" } else { " · HTTPS 인증서 꺼짐" })
    };
    let serve = if value.serve.configured { value.serve.url.as_deref().unwrap_or("등록됨") } else { "등록 안 됨 (soguem remote serve --confirm)" };
    let funnel = if value.serve.funnel { " · Funnel 켜짐 — tailnet 요청을 막는다" } else { "" };
    let mut lines = vec![
        format!("리스너  {listener}"),
        format!("PWA 파일  {}", if value.pwa_available { "있음" } else { "없음 (cargo xtask pwa)" }),
        format!("Tailscale  {account}"),
        format!("serve  {serve}{funnel}"),
        format!("허용 로그인  {}", joined(value.allowed_logins.iter().cloned(), "(없음 — Tailscale 로그인이 필요하다)")),
        format!("연결 기기  {}", joined(value.devices.iter().map(|device| device.label.clone()), "없음")),
    ];
    if !tailnet.phones.is_empty() {
        let phones = tailnet.phones.iter().map(|phone| format!("{}{}", phone.name, if phone.online { "" } else { " (꺼짐)" }));
        lines.push(format!("tailnet 폰  {}", joined(phones, "")));
    }
    if let Some(pairing) = &value.pairing {
        lines.push(format!("연결 코드  발급됨 ({} 까지)", local_time(&pairing.expires_at)));
    }
    lines.join("\n")
}

fn status() -> CommandDef {
    CommandDef::new(
        "status",
        "폰 원격(PWA)의 리스너·Tailscale·serve 주소·허용 로그인·연결 기기를 본다",
        "soguem remote status",
        |ctx: Rc<Ctx>| async move {
            let value = call_remote(APP_OPERATIONS.remote_status, value!({})).await?;
            emit(Renderable::new("remote-status", value, status_text), &ctx.out)
        },
    )
    .details("부를 때 tailscale status·serve status 를 다시 읽는다. 연결 코드 자체는 싣지 않는다(soguem remote pair 가 낸다).")
    .examples(&["soguem remote status", "soguem remote status --format json"])
}

fn serve() -> CommandDef {
    CommandDef::new(
        "serve",
        "tailscale serve 로 이 맥의 https 주소를 폰 PWA 리스너에 잇는다",
        "soguem remote serve --confirm",
        |ctx: Rc<Ctx>| async move {
            let data = call_remote(APP_OPERATIONS.remote_serve, value!({ "confirm": confirmed(&ctx) })).await?;
            let value: AppRemoteServe = reply_of(&data)?;
            if !value.ok {
                let output = if value.output.is_empty() { String::new() } else { format!(": {}", value.output) };
                return Err(wt_error(
                    &format!("tailscale serve 를 걸지 못했습니다{output}"),
                    Some("soguem remote status 로 Tailscale 로그인과 HTTPS 인증서를 보세요."),
                ));
            }
            let compact = |d: &AppRemoteServe| {
                format!("serve 를 걸었습니다: {}\n\n{}", d.status.serve.url.as_deref().unwrap_or("(주소 없음)"), status_text(&d.status))
            };
            emit(Renderable::new("remote-serve", data, compact), &ctx.out)
        },
    )
    .details("tailscale serve --bg --https=443 http://127.0.0.1:47615 를 건다. 이 맥의 443 에 걸린 다른 serve 설정은 덮인다. 끄려면 tailscale serve --https=443 off.")
    .mutating()
    .examples(&["soguem remote serve", "soguem remote serve --confirm"])
}

fn pair_text(value: &AppRemotePair) -> String {
    let opening = match &value.url {
        None => "폰에서 열 주소가 아직 없습니다. soguem remote serve --confirm 로 serve 를 먼저 거세요.".to_owned(),
        Some(url) => format!("폰에서 {url} 을 열고 이 코드를 넣으세요."),
    };
    [format!("연결 코드  {}", value.code), format!("만료  {}", local_time(&value.expires_at)), opening].join("\n")
}

fn pair() -> CommandDef {
    CommandDef::new(
        "pair",
        "폰을 이 맥에 잇는 여섯 자리 연결 코드를 만든다 (10분 뒤 만료)",
        "soguem remote pair [--reset --confirm]",
        |ctx: Rc<Ctx>| async move {
            if ctx.flags.bool("reset")? {
                let value = call_remote(APP_OPERATIONS.remote_pair_reset, value!({ "confirm": confirmed(&ctx) })).await?;
                let compact = |d: &AppRemoteStatus| format!("폰 연결을 모두 끊었습니다.\n\n{}", status_text(d));
                return emit(Renderable::new("remote-pair-reset", value, compact), &ctx.out);
            }
            let value = call_remote(APP_OPERATIONS.remote_pair, value!({})).await?;
            emit(Renderable::new("remote-pair", value, pair_text), &ctx.out)
        },
    )
    .details(
        "코드는 만료 전까지 여러 기기가 쓸 수 있다. --reset 은 연결한 기기를 모두 끊고(쿠키 비밀키를 바꾼다) 남은 코드도 버린다 — --confirm 이 있어야 한다.",
    )
    .writes_app()
    .flags(vec![FlagSpec::boolean("reset", "연결을 모두 끊는다 (--confirm 필요)")])
    .examples(&["soguem remote pair", "soguem remote pair --reset --confirm"])
}

pub fn remote_namespace() -> NamespaceDef {
    NamespaceDef {
        name: "remote".to_owned(),
        summary: "폰 원격(PWA) — 상태·tailscale serve·연결 코드. 앱 없는 맥에서도 쓴다".to_owned(),
        commands: vec![status(), serve(), pair()],
    }
}
