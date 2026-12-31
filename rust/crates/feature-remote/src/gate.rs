use httpkit::{HeaderMap, Method, Url};
use jskit::re;
use jskit::regex::RegexExt;
use shared_base::t;

const LOCAL_HOSTS: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GatePolicy {
    pub allowed_logins: Vec<String>,
    pub allow_localhost: bool,
    pub funnel_on: bool,
    pub trusted_hosts: Vec<String>,
}

pub struct GateInput<'a> {
    pub method: &'a Method,
    pub headers: &'a HeaderMap,
    pub upgrade: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Admitted {
    pub via_serve: bool,
    pub login: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Refused {
    pub status: u16,
    pub reason: String,
}

pub(crate) fn header(headers: &HeaderMap, name: &str) -> Option<String> {
    let separator = if name == "cookie" { "; " } else { ", " };
    let values: Vec<_> = headers.get_all(name).iter().map(|value| String::from_utf8_lossy(value.as_bytes())).collect();
    (!values.is_empty()).then(|| values.join(separator))
}

fn host_name(host: &str) -> String {
    let name = if host.starts_with('[') { host.find(']').map_or("", |end| &host[..=end]) } else { host.split(':').next().unwrap_or_default() };
    name.to_lowercase()
}

fn is_tailnet_host(name: &str) -> bool {
    name.ends_with(".ts.net") && re!("^[a-z0-9.-]+$").test(name)
}

pub fn gate(input: GateInput, policy: &GatePolicy) -> Result<Admitted, Refused> {
    let refused = |status, reason| Err(Refused { status, reason });
    let host = header(input.headers, "host").unwrap_or_default();
    let name = host_name(&host);
    let forwarded_host = header(input.headers, "x-forwarded-host");
    let login = header(input.headers, "tailscale-user-login");
    let via_serve = is_tailnet_host(&name)
        || login.is_some()
        || input.headers.contains_key("x-forwarded-for")
        || forwarded_host.as_deref().is_some_and(|host| is_tailnet_host(&host_name(host)));
    if !LOCAL_HOSTS.contains(&name.as_str()) && !is_tailnet_host(&name) {
        return refused(421, t!("Unknown host."));
    }

    if via_serve {
        if policy.funnel_on {
            return refused(403, t!("Access is blocked because Tailscale Funnel is on. Turn Funnel off."));
        }
        let Some(login) = &login else { return refused(403, t!("Devices without a tailnet login (tagged devices) can't connect.")) };
        if !policy.allowed_logins.iter().any(|candidate| candidate.to_lowercase() == login.to_lowercase()) {
            return refused(403, t!("{login} isn't allowed to connect to this Mac.", login = login));
        }
    } else if !policy.allow_localhost {
        return refused(403, t!("Direct access from this Mac is turned off."));
    }

    let mutating = input.upgrade || !["GET", "HEAD", "OPTIONS"].contains(&input.method.as_str().to_uppercase().as_str());
    if mutating && let Some(origin) = header(input.headers, "origin") {
        let own = [host.as_str(), forwarded_host.as_deref().unwrap_or_default()].into_iter().chain(policy.trusted_hosts.iter().map(String::as_str));
        if !same_origin(&origin, own) {
            return refused(403, t!("The request came from another origin."));
        }
    }
    Ok(Admitted { via_serve, login })
}

fn same_origin<'a>(origin: &str, mut hosts: impl Iterator<Item = &'a str>) -> bool {
    let Ok(parsed) = Url::parse(origin) else { return false };
    let name = parsed.host_str().unwrap_or_default();
    let own = parsed.port().map_or_else(|| name.to_owned(), |port| format!("{name}:{port}")).to_lowercase();
    hosts.any(|host| !host.is_empty() && own == host.to_lowercase())
}
