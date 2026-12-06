import { t } from "../../../shared/i18n.ts";

export interface GatePolicy {
  allowedLogins: readonly string[];
  allowLocalhost: boolean;
  funnelOn: boolean;
  trustedHosts: readonly string[];
}

export interface GateInput {
  method: string;
  headers: Headers;
  upgrade: boolean;
}

export type GateResult =
  | { ok: true; viaServe: boolean; login?: string }
  | { ok: false; status: number; reason: string };

const LOCAL_HOSTS: ReadonlySet<string> = new Set(["localhost", "127.0.0.1", "[::1]"]);

function hostName(host: string): string {
  if (host.startsWith("[")) return host.slice(0, host.indexOf("]") + 1).toLowerCase();
  return (host.split(":")[0] ?? "").toLowerCase();
}

function isTailnetHost(name: string): boolean {
  return name.endsWith(".ts.net") && /^[a-z0-9.-]+$/.test(name);
}

export function gate(input: GateInput, policy: GatePolicy): GateResult {
  const host = input.headers.get("host") ?? "";
  const name = hostName(host);
  const forwardedHost = input.headers.get("x-forwarded-host");
  const login = input.headers.get("tailscale-user-login") ?? undefined;
  const viaServe = isTailnetHost(name) || login !== undefined || input.headers.has("x-forwarded-for")
    || (forwardedHost !== null && isTailnetHost(hostName(forwardedHost)));
  if (!LOCAL_HOSTS.has(name) && !isTailnetHost(name)) return { ok: false, status: 421, reason: t("Unknown host.") };

  if (viaServe) {
    if (policy.funnelOn) return { ok: false, status: 403, reason: t("Access is blocked because Tailscale Funnel is on. Turn Funnel off.") };
    if (login === undefined) return { ok: false, status: 403, reason: t("Devices without a tailnet login (tagged devices) can't connect.") };
    const allowed = policy.allowedLogins.some((candidate) => candidate.toLowerCase() === login.toLowerCase());
    if (!allowed) return { ok: false, status: 403, reason: t("{login} isn't allowed to connect to this Mac.", { login }) };
  } else if (!policy.allowLocalhost) {
    return { ok: false, status: 403, reason: t("Direct access from this Mac is turned off.") };
  }

  const mutating = input.upgrade || !["GET", "HEAD", "OPTIONS"].includes(input.method.toUpperCase());
  if (mutating) {
    const origin = input.headers.get("origin");
    if (origin !== null && !sameOrigin(origin, [host, forwardedHost ?? "", ...policy.trustedHosts])) {
      return { ok: false, status: 403, reason: t("The request came from another origin.") };
    }
  }
  return { ok: true, viaServe, ...(login !== undefined ? { login } : {}) };
}

function sameOrigin(origin: string, hosts: readonly string[]): boolean {
  let parsed: URL;
  try {
    parsed = new URL(origin);
  } catch {
    return false;
  }
  return hosts.some((host) => host !== "" && parsed.host.toLowerCase() === host.toLowerCase());
}
