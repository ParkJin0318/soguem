use jskit::intl::{self, DateOptions, Style};
use serde::Serialize;
use shared_protocol::{REMOTE_INTENTS, REMOTE_TOPIC, RemoteDevice, RemoteDeviceArgs, RemotePushTestReply, RemoteStatus};
use ui_base::prelude::*;
use ui_kit::{Button, ButtonVariant, Card, ConfirmDialog, CopyButton, FormRow, Role, Size, StatusDot, TextField, ToggleRow};
use url::Url;

use crate::qr::qr_svg;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RemoteFormValue {
    pub remote_allowed_logins: Vec<String>,
    pub remote_allow_localhost: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteFormPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_allowed_logins: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_allow_localhost: Option<bool>,
}

jskit::string_enum! {
    pub enum CheckState { Ok = "ok", Missing = "missing", Blocked = "blocked" }
    pub enum CheckAction { Serve = "serve" }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Check {
    pub label: String,
    pub state: CheckState,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<CheckAction>,
}

fn check_look(state: CheckState) -> (Role, String) {
    match state {
        CheckState::Ok => (Role::Green, t!("Ready")),
        CheckState::Missing => (Role::Yellow, t!("Missing")),
        CheckState::Blocked => (Role::Red, t!("Blocked")),
    }
}

pub fn checks(status: &RemoteStatus) -> Vec<Check> {
    let RemoteStatus { tailscale, serve, .. } = status;
    let ready = |ok: bool| if ok { CheckState::Ok } else { CheckState::Missing };
    vec![
        Check {
            label: t!("Listener"),
            state: if status.listening { CheckState::Ok } else { CheckState::Blocked },
            detail: if status.listening {
                t!("Listening on 127.0.0.1:{port}.", port = status.port)
            } else {
                status.error.clone().unwrap_or_else(|| t!("Not open yet."))
            },
            action: None,
        },
        Check {
            label: "PWA".to_owned(),
            state: ready(status.pwa_available),
            detail: if status.pwa_available { t!("A built PWA is available.") } else { t!("The PWA isn't built yet. It's included in the app build.") },
            action: None,
        },
        Check {
            label: "Tailscale".to_owned(),
            state: ready(tailscale.installed && tailscale.logged_in && tailscale.https_enabled),
            detail: if !tailscale.installed {
                t!("Not installed. Install Tailscale and sign in.")
            } else if !tailscale.logged_in {
                tailscale.error.clone().unwrap_or_else(|| t!("Not signed in."))
            } else {
                format!(
                    "{} · {}{}",
                    tailscale.login_name.clone().unwrap_or_else(|| t!("Signed in")),
                    tailscale.dns_name.clone().unwrap_or_else(|| t!("Unknown name")),
                    if tailscale.https_enabled { String::new() } else { t!(" · HTTPS certificates are off") },
                )
            },
            action: None,
        },
        Check {
            label: "serve".to_owned(),
            state: if serve.funnel { CheckState::Blocked } else { ready(serve.configured) },
            detail: if serve.funnel {
                t!("Funnel is on, which blocks phone access. Turn Funnel off.")
            } else if serve.configured {
                serve.url.clone().unwrap_or_else(|| t!("Registered"))
            } else {
                t!("Not registered yet. This opens this Mac's phone listener over https inside the tailnet.")
            },
            action: (!serve.configured && !serve.funnel && tailscale.logged_in).then_some(CheckAction::Serve),
        },
        Check {
            label: t!("Phone"),
            state: ready(!tailscale.phones.is_empty()),
            detail: if tailscale.phones.is_empty() {
                t!("The tailnet has no phone owned by this Mac's owner.")
            } else {
                let names: Vec<String> =
                    tailscale.phones.iter().map(|phone| format!("{}{}", phone.name, if phone.online { String::new() } else { t!(" (offline)") })).collect();
                names.join(", ")
            },
            action: None,
        },
    ]
}

#[component]
fn CheckRow(check: Check, action: Option<Element>) -> Element {
    let (role, label) = check_look(check.state);
    rsx! {
        FormRow { label: check.label,
            div { class: "remote-check",
                span { class: "remote-check-mark", StatusDot { role, label } }
                span { class: "remote-check-detail text-body text-ink-secondary select-text", "{check.detail}" }
                if let Some(action) = action {
                    span { class: "remote-actions", {action} }
                }
            }
        }
    }
}

#[component]
fn PwaQr(url: String) -> Element {
    let label = t!("PWA address QR: {url}", url = url.clone());
    let svg = use_memo(use_reactive!(|url| qr_svg(&url)));
    rsx! {
        if let Some(svg) = svg() {
            div { class: "remote-qr", role: "img", "aria-label": label, dangerous_inner_html: svg }
        }
    }
}

pub fn pair_url(base: &str, code: Option<&str>) -> String {
    let Some(code) = code else { return base.to_owned() };
    let Ok(mut url) = Url::parse(base) else { return base.to_owned() };
    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut placed = false;
    for (key, value) in url.query_pairs().into_owned() {
        if key != "pair" {
            pairs.push((key, value));
        } else if !std::mem::replace(&mut placed, true) {
            pairs.push((key, code.to_owned()));
        }
    }
    if !placed {
        pairs.push(("pair".to_owned(), code.to_owned()));
    }
    url.query_pairs_mut().clear().extend_pairs(pairs);
    url.into()
}

fn local_text(iso: &str, options: &DateOptions) -> String {
    shared_base::from_iso(iso).map_or_else(|| iso.to_owned(), |ms| intl::date(&intl_locale(), options, ms))
}

pub fn clock(iso: &str) -> String {
    local_text(iso, &DateOptions { hour: Some(Style::TwoDigit), minute: Some(Style::TwoDigit), ..DateOptions::default() })
}

pub fn last_seen(iso: &str) -> String {
    let options = DateOptions {
        month: Some(Style::Numeric),
        day: Some(Style::Numeric),
        hour: Some(Style::TwoDigit),
        minute: Some(Style::TwoDigit),
        ..DateOptions::default()
    };
    local_text(iso, &options)
}

pub fn split_logins(text: &str) -> Vec<String> {
    text.split(',').map(|login| jskit::text::trim(login).to_owned()).collect()
}

#[component]
fn DeviceRow(device: RemoteDevice) -> Element {
    let test = use_keyed_intent(REMOTE_INTENTS.push_test, format!("remote.push.test:{}", device.id));
    let remove = use_keyed_intent(REMOTE_INTENTS.device_remove, format!("remote.device.remove:{}", device.id));
    let mut result = use_signal(|| None::<String>);
    let args = RemoteDeviceArgs { device_id: device.id.clone() };
    let state = match &device.last_error {
        _ if !device.subscribed => t!("Not subscribed to notifications"),
        Some(error) => t!("Last push failed: {lastError}", lastError = error.clone()),
        None => t!("Receives notifications"),
    };
    let hint = format!("{} · {}", last_seen(&device.last_seen), result().unwrap_or(state));
    rsx! {
        FormRow { label: device.label.clone(), hint,
            div { class: "remote-actions",
                Button {
                    size: Size::Sm,
                    disabled: !device.subscribed,
                    pending: test.pending,
                    on_click: {
                        let args = args.clone();
                        move |_| {
                            let reply = test.run::<RemotePushTestReply>(&args);
                            spawn(async move {
                                result.set(Some(match reply.await {
                                    Ok(RemotePushTestReply { ok: true, .. }) => t!("Test push sent"),
                                    Ok(RemotePushTestReply { error: Some(error), .. }) => error,
                                    _ => t!("Couldn't send"),
                                }));
                            });
                        }
                    },
                    {t!("Test push")}
                }
                Button { size: Size::Sm, variant: ButtonVariant::Ghost, pending: remove.pending, on_click: move |_| remove.send(&args), {tc!("remote", "Remove")} }
            }
        }
    }
}

#[component]
fn PairingCard(status: RemoteStatus) -> Element {
    let pair_start = use_keyed_intent(REMOTE_INTENTS.pair_start, "remote.pair.start");
    let pairing = status.pairing;
    let url = status.serve.url.filter(|_| !status.serve.funnel);
    let address_hint = if pairing.is_none() {
        t!("Scan the QR code with your phone's camera, open it in Safari and add it to your Home Screen.")
    } else {
        t!("Scan the QR code with your phone's camera, open it in Safari and add it to your Home Screen. The QR code also carries the pairing code.")
    };
    let code_hint = match &pairing {
        Some(pairing) => {
            t!("Valid until {expiresAt}. When soguem on your Home Screen asks for a code, enter this number.", expiresAt = clock(&pairing.expires_at))
        }
        None => t!("Create one when you connect a phone or browser for the first time. Only paired devices can see and control sessions."),
    };
    rsx! {
        Card { title: t!("Phone connection"),
            if let Some(url) = url {
                FormRow { label: t!("PWA address"), hint: address_hint,
                    div { class: "remote-address",
                        PwaQr { url: pair_url(&url, pairing.as_ref().map(|pairing| pairing.code.as_str())) }
                        span { class: "remote-url",
                            span { class: "text-body text-ink select-text", "{url}" }
                            CopyButton { text: url.clone() }
                        }
                    }
                }
            }
            FormRow {
                label: t!("Pairing code"),
                hint: code_hint,
                help: t!("A code is valid for 10 minutes and is discarded after five wrong tries. A paired device keeps a cookie holding a secret key."),
                if let Some(pairing) = &pairing {
                    span {
                        class: "remote-pair-code select-text",
                        "aria-label": t!("Pairing code {code}", code = pairing.code.chars().map(String::from).collect::<Vec<_>>().join(" ")),
                        "{pairing.code}"
                    }
                } else {
                    div { class: "remote-actions",
                        Button { size: Size::Sm, pending: pair_start.pending, on_click: move |_| pair_start.send(json!({})), {t!("Create pairing code")} }
                    }
                }
            }
        }
    }
}

#[component]
pub fn RemoteSettingsForm(value: RemoteFormValue, on_change: EventHandler<RemoteFormPatch>) -> Element {
    let status = use_topic::<RemoteStatus>(REMOTE_TOPIC);
    let status = status();
    let serve = use_keyed_intent(REMOTE_INTENTS.serve, "remote.serve");
    let refresh = use_keyed_intent(REMOTE_INTENTS.refresh, "remote.refresh");
    let pair_reset = use_keyed_intent(REMOTE_INTENTS.pair_reset, "remote.pair.reset");
    let mut confirm_reset = use_signal(|| false);
    let resetting = pair_reset.pending;
    let placeholder =
        status.as_ref().map(|status| status.allowed_logins.join(", ")).filter(|logins| !logins.is_empty()).unwrap_or_else(|| "you@example.com".to_owned());
    rsx! {
        Card {
            title: t!("Connection status"),
            trailing: rsx! {
                Button { size: Size::Sm, variant: ButtonVariant::Ghost, pending: refresh.pending, on_click: move |_| refresh.send(json!({})), {t!("Check again")} }
            },
            if let Some(status) = &status {
                for check in checks(status) {
                    CheckRow {
                        key: "{check.label}",
                        action: check.action.map(|CheckAction::Serve| {
                            let serve = serve.clone();
                            rsx! {
                                Button { size: Size::Sm, pending: serve.pending, on_click: move |_| serve.send(json!({})), {t!("Register")} }
                            }
                        }),
                        check,
                    }
                }
            } else {
                div { class: "form-note", {t!("Getting status from the server.")} }
            }
        }
        if let Some(status) = &status {
            PairingCard { status: status.clone() }
            if !status.devices.is_empty() {
                Card { title: t!("Devices that receive notifications"),
                    for device in status.devices.clone() {
                        DeviceRow { key: "{device.id}", device }
                    }
                    div { class: "form-note",
                        {t!("Session notifications that show as banners on the Mac are also sent to subscribed devices. They aren't sent while you're viewing that session on the phone.")}
                    }
                }
            }
        }
        Card { title: t!("Allowed access"),
            FormRow {
                label: t!("tailnet logins"),
                hint: t!("Separate with commas. Leave empty to allow only this Mac's owner."),
                help: t!("Checked against the login that tailscale serve attaches to each request (Tailscale-User-Login). Tagged devices without a login and requests through Funnel are always blocked."),
                TextField {
                    placeholder,
                    value: value.remote_allowed_logins.join(", "),
                    on_change: move |text: String| on_change.call(RemoteFormPatch { remote_allowed_logins: Some(split_logins(&text)), ..RemoteFormPatch::default() }),
                }
            }
            ToggleRow {
                label: t!("Browser access from this Mac"),
                hint: t!("Allows connections opened at 127.0.0.1 without going through serve."),
                help: t!("Use this to check the PWA on this Mac. This path also admits only browsers paired with a pairing code, and the Origin check blocks requests sent by other sites."),
                checked: value.remote_allow_localhost,
                on_change: move |allow| on_change.call(RemoteFormPatch { remote_allow_localhost: Some(allow), ..RemoteFormPatch::default() }),
            }
            FormRow {
                label: t!("Paired devices"),
                hint: t!("Disconnects every phone and browser. To use one again, pair it with a new pairing code."),
                div { class: "remote-actions",
                    Button { size: Size::Sm, pending: resetting, on_click: move |_| confirm_reset.set(true), {t!("Disconnect all…")} }
                }
            }
        }
        ConfirmDialog {
            open: confirm_reset(),
            title: t!("Disconnect all paired devices"),
            danger: true,
            confirm_label: t!("Disconnect all"),
            message: rsx! { {t!("Every phone and browser will need a new pairing code to get back in.")} },
            on_confirm: move |()| pair_reset.send(json!({})),
            on_close: move |()| confirm_reset.set(false),
        }
    }
}
