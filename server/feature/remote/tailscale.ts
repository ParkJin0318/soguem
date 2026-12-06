import { existsSync } from "node:fs";
import type { ProcessRunning } from "../../core/data/process-runner.ts";
import { jbool, jget, jobj, jstr, jstrings, parseJSON, type JSONValue } from "../../../shared/session/json-value.ts";
import type { RemotePhone, RemoteServe, RemoteTailscale } from "../../../shared/protocol/remote.ts";
import { t } from "../../../shared/i18n.ts";

const ENVIRONMENT = { TAILSCALE_BE_CLI: "1" } as const;
const TIMEOUT_SECONDS = 15;

const CANDIDATES = ["/Applications/Tailscale.app/Contents/MacOS/Tailscale", "/opt/homebrew/bin/tailscale", "/usr/local/bin/tailscale"];

const PHONE_OS: ReadonlySet<string> = new Set(["iOS", "android"]);

const NOT_INSTALLED: RemoteTailscale = { installed: false, loggedIn: false, httpsEnabled: false, phones: [] };

export function parseStatus(json: JSONValue | undefined): Omit<RemoteTailscale, "installed"> {
  const backendState = jstr(jget(json, "BackendState"));
  const dns = jstr(jget(json, "Self", "DNSName"))?.replace(/\.$/, "");
  const userID = jget(json, "Self", "UserID");
  const login = userID === undefined ? undefined : jstr(jget(json, "User", String(userID), "LoginName"));
  const phones: RemotePhone[] = Object.values(jobj(jget(json, "Peer")) ?? {})
    .filter((peer) => PHONE_OS.has(jstr(jget(peer, "OS")) ?? "") && userID !== undefined && String(jget(peer, "UserID")) === String(userID))
    .map((peer) => ({ name: jstr(jget(peer, "HostName")) ?? jstr(jget(peer, "OS")) ?? t("Phone"), online: jbool(jget(peer, "Online")) === true }));
  return {
    loggedIn: backendState === "Running",
    ...(dns !== undefined && dns !== "" ? { dnsName: dns } : {}),
    ...(login !== undefined ? { loginName: login } : {}),
    httpsEnabled: jstrings(jget(json, "CertDomains")).length > 0,
    phones,
  };
}

export function parseServeStatus(json: JSONValue | undefined, port: number): RemoteServe {
  const funnel = Object.values(jobj(jget(json, "AllowFunnel")) ?? {}).some((value) => jbool(value) === true);
  let url: string | undefined;
  for (const [hostPort, site] of Object.entries(jobj(jget(json, "Web")) ?? {})) {
    for (const handler of Object.values(jobj(jget(site, "Handlers")) ?? {})) {
      const proxy = jstr(jget(handler, "Proxy")) ?? "";
      if (!/^(http:\/\/)?(127\.0\.0\.1|localhost):\d+\/?$/.test(proxy) || !proxy.includes(`:${port}`)) continue;
      const [host, servePort] = hostPort.split(":");
      url = servePort === undefined || servePort === "443" ? `https://${host}` : `https://${host}:${servePort}`;
    }
  }
  return { configured: url !== undefined, funnel, ...(url !== undefined ? { url } : {}) };
}

export class Tailscale {
  constructor(
    private readonly runner: ProcessRunning,
    private readonly exists: (path: string) => boolean = existsSync,
    private readonly pathEnv: () => string | undefined = () => process.env.PATH,
    private readonly candidates: readonly string[] = CANDIDATES,
  ) {}

  binary(): string | undefined {
    const fromPath = (this.pathEnv() ?? "").split(":").filter(Boolean).map((directory) => `${directory}/tailscale`).find((candidate) => this.exists(candidate));
    return this.candidates.find((candidate) => this.exists(candidate)) ?? fromPath;
  }

  async status(): Promise<RemoteTailscale> {
    const binary = this.binary();
    if (binary === undefined) return NOT_INSTALLED;
    const result = await this.call(binary, ["status", "--json"]);
    const json = parseJSON(result.stdout);
    if (json === undefined) {
      return { installed: true, loggedIn: false, httpsEnabled: false, phones: [], error: (result.stderr || result.stdout).trim().slice(0, 300) || t("Couldn't read tailscale status.") };
    }
    return { installed: true, ...parseStatus(json) };
  }

  async serveStatus(port: number): Promise<RemoteServe> {
    const binary = this.binary();
    if (binary === undefined) return { configured: false, funnel: false };
    const result = await this.call(binary, ["serve", "status", "--json"]);
    return parseServeStatus(parseJSON(result.stdout.trim() === "" ? "{}" : result.stdout), port);
  }

  async registerServe(port: number): Promise<{ ok: boolean; output: string; serve: RemoteServe }> {
    const binary = this.binary();
    if (binary === undefined) return { ok: false, output: t("Tailscale isn't installed."), serve: { configured: false, funnel: false } };
    const result = await this.call(binary, ["serve", "--bg", "--https=443", `http://127.0.0.1:${port}`]);
    const serve = await this.serveStatus(port);
    return { ok: result.exitCode === 0 && serve.configured, output: `${result.stdout}${result.stderr}`.trim(), serve };
  }

  private async call(binary: string, args: string[]): Promise<{ exitCode: number; stdout: string; stderr: string }> {
    try {
      return await this.runner.run(binary, args, { environment: ENVIRONMENT, timeout: TIMEOUT_SECONDS });
    } catch (error) {
      return { exitCode: 127, stdout: "", stderr: error instanceof Error ? error.message : String(error) };
    }
  }
}
