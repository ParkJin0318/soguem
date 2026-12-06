import { assertConfirmed, confirmed, type CommandDef, type NamespaceDef } from "../core/command.ts";
import { AppUnavailableError, WtError } from "../core/errors.ts";
import { emit } from "../core/output.ts";
import {
  UnknownOperationError, appHome, callApp, protocolMismatch, readEndpoint, relaunchServer, serverAgent, serverAgentState, serverProtocol, wakeServer,
} from "../app/client.ts";
import { APP_OPERATIONS, type AppServerSetup } from "../app/protocol.ts";
import { SYSTEM_OPERATIONS as OPS, type ServerLeaving, type ServerStatus } from "../app/gateway/system.ts";
import { CLI_PROTOCOL } from "../../../shared/protocol/daemon.ts";

const LEAVE_WAIT_MS = 15_000;

function runningPid(): number | undefined {
  try {
    return readEndpoint().pid;
  } catch (error) {
    if (error instanceof AppUnavailableError) return undefined;
    throw error;
  }
}

function downStatus(): ServerStatus {
  const home = appHome();
  return { label: serverAgent(home).label, ...serverAgentState(home), home, reachable: false };
}

async function whenGone(pid: number): Promise<void> {
  const deadline = Date.now() + LEAVE_WAIT_MS;
  while (runningPid() === pid) {
    if (Date.now() > deadline) throw new WtError("서버가 내려가지 않았습니다.", { hint: "soguem server status 와 데이터 폴더의 logs/server.log 를 보세요." });
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

type ShownStatus = ServerStatus & { protocol?: { server: number | null; cli: number } };

function statusText(value: ShownStatus): string {
  if (!value.installed && value.pid === undefined) return `서버가 설치되어 있지 않습니다 (${value.label})\n앱을 한 번 열거나 레포의 scripts/install-server.sh 를 실행하세요.`;
  const lines = [
    `${value.label}  ${value.pid === undefined ? "내려가 있음" : `도는 중 (pid ${value.pid}${value.installed ? "" : " · launchd 에이전트 없이 띄움"})`}`,
    `데이터 폴더  ${value.home}`,
    `CLI·MCP 접속  ${value.reachable ? "됨" : "안 됨"}`,
  ];
  if (value.attended !== undefined) lines.push(`붙은 앱  ${value.attended === 0 ? "없음" : `${value.attended}개`}`);
  if (value.build !== undefined) lines.push(`실행본  ${value.build}`);
  if (value.startedAt !== undefined) lines.push(`시작  ${value.startedAt}`);
  if (value.protocol !== undefined) {
    const mismatch = protocolMismatch(value.protocol.server);
    lines.push(`계약 판  ${mismatch === undefined ? `${value.protocol.cli} (서버·CLI 같음)` : mismatch}`);
  }
  return lines.join("\n");
}

const statusCommand: CommandDef = {
  name: "status",
  summary: "서버가 도는지, CLI·MCP 가 붙는지, 앱이 붙어 있는지 본다",
  usage: "soguem server status",
  examples: ["soguem server status", "soguem server status --format json"],
  async run(ctx) {
    const value: ShownStatus = runningPid() === undefined
      ? downStatus()
      : { ...(await callApp<ServerStatus>(OPS.serverStatus)), protocol: { server: serverProtocol() ?? null, cli: CLI_PROTOCOL } };
    emit({ label: "server-status", data: value, compact: statusText }, ctx.out);
  },
};

const start: CommandDef = {
  name: "start",
  summary: "내려간 서버를 띄운다 — 이미 돌면 그대로 둔다",
  usage: "soguem server start",
  writesApp: true,
  async run(ctx) {
    const home = appHome();
    if (!serverAgentState(home).installed) {
      throw new WtError("서버가 설치되어 있지 않습니다.", { hint: "앱을 한 번 열거나 soguem 레포의 scripts/install-server.sh 를 실행하세요." });
    }
    if (!(await wakeServer(home))) throw new WtError("서버를 띄웠지만 접속 정보가 생기지 않았습니다.", { hint: "soguem server status 와 데이터 폴더의 logs/server.log 를 보세요." });
    emit({ label: "server-start", data: await callApp<ServerStatus>(OPS.serverStatus), compact: statusText }, ctx.out);
  },
};

const stop: CommandDef = {
  name: "stop",
  summary: "서버를 내린다 — 도는 세션과 미팅 정리가 끊긴다. 다음에 앱을 열거나 CLI 가 부르면 다시 뜬다",
  usage: "soguem server stop --confirm",
  mutating: true,
  async run(ctx) {
    if (runningPid() === undefined) {
      const label = serverAgent().label;
      emit({ label: "server-stop", data: { label }, compact: () => `이미 내려가 있습니다: ${label}` }, ctx.out);
      return;
    }
    const left = await callApp<ServerLeaving>(OPS.serverStop, { confirm: confirmed(ctx) });
    await whenGone(left.pid);
    emit({ label: "server-stop", data: { label: left.label }, compact: () => `내렸습니다: ${left.label}` }, ctx.out);
  },
};

const restart: CommandDef = {
  name: "restart",
  summary: "서버를 다시 띄운다 — 도는 세션과 미팅 정리가 끊긴다",
  usage: "soguem server restart --confirm",
  mutating: true,
  async run(ctx) {
    let left: ServerLeaving;
    try {
      left = await callApp<ServerLeaving>(OPS.serverRestart, { confirm: confirmed(ctx) });
    } catch (error) {
      if (!(error instanceof UnknownOperationError)) throw error;
      const pid = runningPid();
      assertConfirmed(ctx, `서버를 다시 띄운다 (${serverAgent().label} — 이 CLI 보다 옛 서버라 launchd 로)`);
      if (pid === undefined || !relaunchServer()) throw error;
      left = { label: serverAgent().label, pid };
    }
    await whenGone(left.pid);
    emit({ label: "server-restart", data: await callApp<ServerStatus>(OPS.serverStatus), compact: statusText }, ctx.out);
  },
};

function setupText(value: AppServerSetup): string {
  const lines = [
    `vault  ${value.vaultPath === "" ? "(없음)" : value.vaultPath}`,
    `켠 모듈  ${value.modules.length === 0 ? "(없음)" : value.modules.join(", ")}`,
  ];
  if (value.restarting) lines.push("켠 모듈이 바뀌어 서버가 다시 뜹니다.");
  for (const job of value.jobs) lines.push(`설치 ${job.id}  ${job.state === "running" ? "도는 중" : job.state === "done" ? "끝남" : "실패"} — ${job.detail}`);
  return lines.join("\n");
}

const SETUP_POLL_MS = 2000;
const SETUP_WAIT_MS = 40 * 60_000;

const setup: CommandDef = {
  name: "setup",
  summary: "앱이 없는 맥의 서버 설정 — vault·켤 모듈·지식 검색 모델 설치",
  usage: "soguem server setup [--vault <폴더>] [--module wiki,…] [--models] [--wait] --confirm",
  details: "앱의 설정 화면과 [설치]가 하는 일을 CLI 로 한다. 켠 모듈이 바뀌면 서버가 다시 뜬다(도는 세션이 끊긴다). "
    + "--models 는 llama.cpp·임베딩 GGUF·재순위 GGUF 를 갖춘다(재순위는 처음 한 번 uv 로 변환해 몇 분 걸린다). --wait 면 설치가 끝날 때까지 지켜본다. 인자 없이 부르면 지금 설정만 보인다.",
  mutating: true,
  flags: [
    { name: "vault", type: "string", description: "vault 폴더(vault.json 이 있는 지식 저장소)" },
    { name: "module", type: "list", description: "더 켤 모듈(쉼표로) — 지식 검색에 위키를 넣으려면 wiki" },
    { name: "models", type: "boolean", description: "지식 검색 모델을 설치한다" },
    { name: "wait", type: "boolean", description: "설치가 끝날 때까지 지켜본다" },
  ],
  examples: ["soguem server setup --vault ~/notes --module wiki --models --wait --confirm", "soguem server setup --confirm"],
  async run(ctx) {
    const vault = ctx.flags.str("vault");
    const modules = ctx.flags.list("module");
    const models = ctx.flags.bool("models");
    let value = await callApp<AppServerSetup>(APP_OPERATIONS.serverSetup, {
      ...(vault === undefined ? {} : { vaultPath: vault }), ...(modules === undefined ? {} : { modules }), ...(models ? { models: true } : {}),
      confirm: confirmed(ctx),
    });
    if (ctx.flags.bool("wait")) {
      const deadline = Date.now() + SETUP_WAIT_MS;
      if (value.restarting) await new Promise((resolve) => setTimeout(resolve, SETUP_POLL_MS));
      while (Date.now() < deadline && (value.restarting || value.jobs.some((job) => job.state === "running"))) {
        await new Promise((resolve) => setTimeout(resolve, SETUP_POLL_MS));
        try {
          value = await callApp<AppServerSetup>(APP_OPERATIONS.serverSetup, {});
          if (models && value.jobs.length === 0) value = await callApp<AppServerSetup>(APP_OPERATIONS.serverSetup, { models: true, confirm: confirmed(ctx) });
        } catch {
        }
      }
    }
    emit({ label: "server-setup", data: value, compact: setupText }, ctx.out);
  },
};

export const serverNamespace: NamespaceDef = {
  name: "server",
  summary: "soguem-server(launchd 에이전트)의 상태·켜고 끄기·앱 없는 맥의 설정",
  commands: [statusCommand, start, stop, restart, setup],
};
