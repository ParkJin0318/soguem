import { existsSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import { AppUnavailableError, WtError } from "../core/errors.ts";
import { APP_ENDPOINT_FILE, type AppEndpoint } from "./protocol.ts";
import { callScope } from "./call-scope.ts";
import { LineBuffer } from "../../../shared/line-buffer.ts";
import { serviceLabel } from "../../../shared/protocol/server.ts";
import {
  CLI_CALL_HEADERS, CLI_PROTOCOL, CLI_PROTOCOL_HEADER, CLI_STREAM_TYPE, type CliCall, type CliStreamLine,
} from "../../../shared/protocol/daemon.ts";
import { cliError, cliFailure } from "../../../shared/protocol/cli-errors.ts";
import { errorMessage } from "../../../shared/strings.ts";

export const LIVE_HOME = join(homedir(), "Library", "Application Support", "soguem");
const TIMEOUT_MS = 30_000;
const WAKE_TIMEOUT_MS = 20_000;

export function appHome(): string {
  return process.env.SOGUEM_CLI_APP_HOME || LIVE_HOME;
}

const START_HINT = "soguem 앱을 한 번 열거나 `soguem server start` 를 실행하세요. 앱이 없는 맥은 soguem 레포의 scripts/install-server.sh 로 서버를 설치합니다. 개발 실행에 붙으려면 SOGUEM_CLI_APP_HOME 을 그 데이터 폴더로 주세요.";

export function serverAgent(home = appHome()): { label: string; plist: string; domain: string } {
  const label = serviceLabel(home, LIVE_HOME);
  const uid = process.getuid?.() ?? 501;
  return { label, plist: join(homedir(), "Library", "LaunchAgents", `${label}.plist`), domain: `gui/${uid}/${label}` };
}

export async function wakeServer(home = appHome()): Promise<boolean> {
  const agent = serverAgent(home);
  if (!existsSync(agent.plist)) return false;
  const loaded = agentLoaded(agent.domain);
  if (!loaded) spawnSync("/bin/launchctl", ["bootstrap", agent.domain.replace(/\/[^/]+$/, ""), agent.plist], { stdio: "ignore" });
  spawnSync("/bin/launchctl", ["kickstart", agent.domain], { stdio: "ignore" });
  const deadline = Date.now() + WAKE_TIMEOUT_MS;
  while (Date.now() < deadline) {
    try {
      readEndpoint(home);
      return true;
    } catch {
      await new Promise((resolve) => setTimeout(resolve, 200));
    }
  }
  return false;
}

export function relaunchServer(home = appHome()): boolean {
  const agent = serverAgent(home);
  if (!existsSync(agent.plist)) return false;
  return spawnSync("/bin/launchctl", ["kickstart", "-k", agent.domain], { stdio: "ignore" }).status === 0;
}

function agentLoaded(domain: string): boolean {
  return spawnSync("/bin/launchctl", ["print", domain], { stdio: "ignore" }).status === 0;
}

export function serverAgentState(home = appHome()): { installed: boolean; loaded: boolean } {
  const agent = serverAgent(home);
  return { installed: existsSync(agent.plist), loaded: agentLoaded(agent.domain) };
}

function alive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return (error as NodeJS.ErrnoException).code === "EPERM";
  }
}

export function readEndpoint(home = appHome()): AppEndpoint {
  let text: string;
  try {
    text = readFileSync(join(home, APP_ENDPOINT_FILE), "utf8");
  } catch {
    throw new AppUnavailableError(`soguem 서버가 떠 있지 않습니다 (${home})`, START_HINT);
  }
  let endpoint: Partial<AppEndpoint>;
  try {
    endpoint = JSON.parse(text) as Partial<AppEndpoint>;
  } catch {
    throw new AppUnavailableError("soguem 앱의 접속 정보를 읽을 수 없습니다", START_HINT);
  }
  if (typeof endpoint.port !== "number" || typeof endpoint.token !== "string" || typeof endpoint.pid !== "number") {
    throw new AppUnavailableError("soguem 앱의 접속 정보가 깨졌습니다", START_HINT);
  }
  if (!alive(endpoint.pid)) throw new AppUnavailableError(`soguem 서버가 떠 있지 않습니다 (${home})`, START_HINT);
  return endpoint as AppEndpoint;
}

function bypassProxyForLoopback(): void {
  const current = process.env.NO_PROXY ?? process.env.no_proxy ?? "";
  if (current.split(",").map((entry) => entry.trim()).includes("127.0.0.1")) return;
  process.env.NO_PROXY = process.env.no_proxy = current === "" ? "127.0.0.1" : `${current},127.0.0.1`;
}

const PROXY_FIXED_ENV = "SOGUEM_CLI_PROXY_FIXED";

export function relaunchWithoutLoopbackProxy(env: Readonly<Record<string, string | undefined>> = process.env, argv: readonly string[] = process.argv): number | undefined {
  const proxied = [env.HTTP_PROXY, env.http_proxy].some((value) => value !== undefined && value !== "");
  if (!proxied || env[PROXY_FIXED_ENV] === "1") return undefined;
  const current = env.NO_PROXY ?? env.no_proxy ?? "";
  if (current.split(",").map((entry) => entry.trim()).includes("127.0.0.1")) return undefined;
  const noProxy = current === "" ? "127.0.0.1" : `${current},127.0.0.1`;
  const bundled = (argv[1] ?? "").startsWith("/$bunfs/");
  const args = argv.slice(bundled ? 2 : 1);
  const result = spawnSync(process.execPath, args, {
    stdio: "inherit",
    env: { ...env, NO_PROXY: noProxy, no_proxy: noProxy, [PROXY_FIXED_ENV]: "1" },
  });
  return result.status ?? 1;
}

async function liveEndpoint(): Promise<AppEndpoint> {
  try {
    return readEndpoint();
  } catch (error) {
    if (!(error instanceof AppUnavailableError) || !(await wakeServer())) throw error;
    return readEndpoint();
  }
}

let announced: number | null | undefined;
const noted = new WeakSet<object>();

export function serverProtocol(): number | null | undefined {
  return announced;
}

export function protocolMismatch(server: number | null): string | undefined {
  if (server === CLI_PROTOCOL) return undefined;
  const versions = `계약 판 서버 ${server ?? "표시 없음"} · CLI ${CLI_PROTOCOL}`;
  return server !== null && server > CLI_PROTOCOL
    ? `이 CLI 가 soguem 서버보다 옛것입니다(${versions}). 오래 떠 있던 프로세스(터미널 MCP 등)면 다시 띄우고, 아니면 \`ls -l ~/.local/bin/soguem\` 가 서버가 깐 CLI(<데이터 폴더>/server/bin/soguem)를 가리키는지 보세요.`
    : `soguem 서버가 이 CLI 보다 옛것입니다(${versions}). 서버가 새 실행본으로 갈아타기 전이면 \`soguem server restart --confirm\` 으로 지금 갈아탑니다. 그래도 같으면 앱을 다시 설치하세요.`;
}

function readProtocol(response: Response): number | null {
  const raw = response.headers.get(CLI_PROTOCOL_HEADER);
  const value = raw === null ? Number.NaN : Number(raw);
  return Number.isInteger(value) ? value : null;
}

function noteProtocol(server: number | null): void {
  const mismatch = server === null ? undefined : protocolMismatch(server);
  const scope = callScope();
  if (mismatch === undefined || scope === undefined || scope.quiet || noted.has(scope)) return;
  noted.add(scope);
  scope.io.stderr(`참고: ${mismatch}\n`);
}

export class UnknownOperationError extends WtError {
  constructor(readonly operation: string, server: number | null = null) {
    const mismatch = protocolMismatch(server);
    super(`이 서버에서 쓸 수 없는 명령입니다 (${operation})`, {
      hint: mismatch === undefined ? "앱 설정에서 그 모듈을 켰는지 보세요." : `앱 설정에서 그 모듈을 켰는지 보세요. 켰다면 ${mismatch}`,
    });
    this.name = "UnknownOperationError";
  }
}

export type AppTransport = (operation: string, args: object, call: CliCall) => Promise<unknown>;

let transport: AppTransport | undefined;

export function setAppTransport(next: AppTransport | undefined): void {
  transport = next;
}

export function inProcessTransport(invoke: (operation: string, args: unknown, call: CliCall) => Promise<unknown>): AppTransport {
  return async (operation, args, call) => {
    let value: unknown;
    try {
      value = await invoke(operation, JSON.parse(JSON.stringify(args)) as unknown, call);
    } catch (error) {
      throw cliError(cliFailure(error));
    }
    return JSON.parse(JSON.stringify(value ?? null)) as unknown;
  };
}

function callOf(signal: AbortSignal): CliCall {
  const scope = callScope();
  return {
    log: (text) => {
      if (scope !== undefined && !scope.quiet) scope.io.stderr(`${text}\n`);
    },
    signal,
    cwd: scope?.cwd ?? process.cwd(),
  };
}

function callHeaders(call: CliCall): Record<string, string> {
  return {
    ...(call.cwd !== undefined ? { [CLI_CALL_HEADERS.cwd]: encodeURIComponent(call.cwd) } : {}),
  };
}

export async function callApp<T>(operation: string, args: object = {}, given?: AppEndpoint, timeoutMs = TIMEOUT_MS): Promise<T> {
  const chosen = callScope()?.transport ?? transport;
  if (chosen !== undefined && given === undefined) {
    announced = CLI_PROTOCOL;
    return (await chosen(operation, args, callOf(new AbortController().signal))) as T;
  }
  const endpoint = given ?? await liveEndpoint();
  bypassProxyForLoopback();
  const idle = new AbortController();
  let timer = setTimeout(() => idle.abort(new DOMException("timeout", "TimeoutError")), timeoutMs);
  const rearm = (): void => {
    clearTimeout(timer);
    timer = setTimeout(() => idle.abort(new DOMException("timeout", "TimeoutError")), timeoutMs);
  };
  const call = callOf(idle.signal);
  try {
    let response: Response;
    try {
      response = await fetch(`http://127.0.0.1:${endpoint.port}/cli/${encodeURIComponent(operation)}`, {
        method: "POST",
        headers: {
          authorization: `Bearer ${endpoint.token}`, "content-type": "application/json", accept: `${CLI_STREAM_TYPE}, application/json`,
          ...callHeaders(call),
        },
        body: JSON.stringify(args),
        signal: idle.signal,
      });
    } catch (error) {
      throw new AppUnavailableError(`soguem 서버에 닿지 않습니다: ${errorMessage(error)}`, START_HINT);
    }
    if (response.status === 401) {
      throw new AppUnavailableError("soguem 서버가 이 접속 정보를 받지 않습니다", "서버가 다시 뜨는 중일 수 있습니다. 잠시 뒤 다시 실행하세요.");
    }
    announced = readProtocol(response);
    if (response.status === 404) throw new UnknownOperationError(operation, announced);
    noteProtocol(announced);
    const reply = (response.headers.get("content-type") ?? "").includes(CLI_STREAM_TYPE)
      ? await readStream(response, call, rearm, operation)
      : await readWhole(response);
    if (!reply.ok) throw cliError(reply);
    return reply.value as T;
  } finally {
    clearTimeout(timer);
  }
}

type FinalLine = Extract<CliStreamLine, { ok: boolean }>;

async function readWhole(response: Response): Promise<FinalLine> {
  try {
    return (await response.json()) as FinalLine;
  } catch {
    throw new WtError(`soguem 서버의 답을 읽을 수 없습니다 (HTTP ${response.status})`);
  }
}

async function readStream(response: Response, call: CliCall, rearm: () => void, operation: string): Promise<FinalLine> {
  const reader = response.body?.getReader();
  if (reader === undefined) throw new WtError(`soguem 서버의 답이 비었습니다 (${operation})`);
  const lines = new LineBuffer();
  const take = (raw: string): FinalLine | undefined => {
    if (raw.trim() === "") return undefined;
    let line: CliStreamLine;
    try {
      line = JSON.parse(raw) as CliStreamLine;
    } catch {
      throw new WtError(`soguem 서버의 답을 읽을 수 없습니다: ${raw.slice(0, 200)}`);
    }
    if ("log" in line) call.log(line.log);
    else if ("ok" in line) return line;
    return undefined;
  };
  try {
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      rearm();
      for (const line of lines.push(value)) {
        const final = take(line);
        if (final !== undefined) return final;
      }
    }
  } catch (error) {
    if (error instanceof WtError) throw error;
    throw new AppUnavailableError(`soguem 서버의 답이 끊겼습니다 (${operation}): ${errorMessage(error)}`, START_HINT);
  }
  const final = take(lines.rest());
  if (final !== undefined) return final;
  throw new AppUnavailableError(`soguem 서버가 답을 마치지 않고 끊었습니다 (${operation})`, START_HINT);
}
