import { confirmed, type CommandDef, type NamespaceDef } from "../core/command.ts";
import { WtError } from "../core/errors.ts";
import { emit } from "../core/output.ts";
import { UnknownOperationError, callApp } from "../app/client.ts";
import { localTime } from "../app/format.ts";
import { APP_OPERATIONS, type AppRemotePair, type AppRemoteServe, type AppRemoteStatus } from "../app/protocol.ts";

const ENABLE_HINT = "앱이 없는 맥은 soguem server setup --module remote --confirm 로 폰 원격 모듈을 켭니다. 앱이 있으면 설정의 「폰 원격」에서 켭니다.";

async function callRemote<T>(operation: string, args: object = {}): Promise<T> {
  try {
    return await callApp<T>(operation, args);
  } catch (error) {
    if (!(error instanceof UnknownOperationError)) throw error;
    throw new WtError(`폰 원격 모듈이 꺼져 있거나 서버가 이 명령을 모릅니다 (${operation})`, { hint: ENABLE_HINT });
  }
}

function statusText(value: AppRemoteStatus): string {
  const tailnet = value.tailscale;
  const lines = [
    `리스너  ${value.listening ? `127.0.0.1:${value.port}` : `닫힘${value.error === undefined ? "" : ` — ${value.error}`}`}`,
    `PWA 파일  ${value.pwaAvailable ? "있음" : "없음 (bun run build:pwa)"}`,
    `Tailscale  ${!tailnet.installed ? "설치 안 됨" : !tailnet.loggedIn ? `로그인 안 됨${tailnet.error === undefined ? "" : ` — ${tailnet.error}`}` : `${tailnet.dnsName ?? "(이름 없음)"}${tailnet.httpsEnabled ? "" : " · HTTPS 인증서 꺼짐"}`}`,
    `serve  ${value.serve.configured ? value.serve.url ?? "등록됨" : "등록 안 됨 (soguem remote serve --confirm)"}${value.serve.funnel ? " · Funnel 켜짐 — tailnet 요청을 막는다" : ""}`,
    `허용 로그인  ${value.allowedLogins.length === 0 ? "(없음 — Tailscale 로그인이 필요하다)" : value.allowedLogins.join(", ")}`,
    `연결 기기  ${value.devices.length === 0 ? "없음" : value.devices.map((device) => device.label).join(", ")}`,
  ];
  if (tailnet.phones.length > 0) lines.push(`tailnet 폰  ${tailnet.phones.map((phone) => `${phone.name}${phone.online ? "" : " (꺼짐)"}`).join(", ")}`);
  if (value.pairing !== undefined) lines.push(`연결 코드  발급됨 (${localTime(value.pairing.expiresAt)} 까지)`);
  return lines.join("\n");
}

const status: CommandDef = {
  name: "status",
  summary: "폰 원격(PWA)의 리스너·Tailscale·serve 주소·허용 로그인·연결 기기를 본다",
  usage: "soguem remote status",
  details: "부를 때 tailscale status·serve status 를 다시 읽는다. 연결 코드 자체는 싣지 않는다(soguem remote pair 가 낸다).",
  examples: ["soguem remote status", "soguem remote status --format json"],
  async run(ctx) {
    emit({ label: "remote-status", data: await callRemote<AppRemoteStatus>(APP_OPERATIONS.remoteStatus), compact: statusText }, ctx.out);
  },
};

const serve: CommandDef = {
  name: "serve",
  summary: "tailscale serve 로 이 맥의 https 주소를 폰 PWA 리스너에 잇는다",
  usage: "soguem remote serve --confirm",
  details: "tailscale serve --bg --https=443 http://127.0.0.1:47615 를 건다. 이 맥의 443 에 걸린 다른 serve 설정은 덮인다. 끄려면 tailscale serve --https=443 off.",
  mutating: true,
  examples: ["soguem remote serve", "soguem remote serve --confirm"],
  async run(ctx) {
    const value = await callRemote<AppRemoteServe>(APP_OPERATIONS.remoteServe, { confirm: confirmed(ctx) });
    if (!value.ok) throw new WtError(`tailscale serve 를 걸지 못했습니다${value.output === "" ? "" : `: ${value.output}`}`, { hint: "soguem remote status 로 Tailscale 로그인과 HTTPS 인증서를 보세요." });
    emit({ label: "remote-serve", data: value, compact: (d) => `serve 를 걸었습니다: ${d.status.serve.url ?? "(주소 없음)"}\n\n${statusText(d.status)}` }, ctx.out);
  },
};

function pairText(value: AppRemotePair): string {
  const lines = [`연결 코드  ${value.code}`, `만료  ${localTime(value.expiresAt)}`];
  lines.push(value.url === undefined
    ? "폰에서 열 주소가 아직 없습니다. soguem remote serve --confirm 로 serve 를 먼저 거세요."
    : `폰에서 ${value.url} 을 열고 이 코드를 넣으세요.`);
  return lines.join("\n");
}

const pair: CommandDef = {
  name: "pair",
  summary: "폰을 이 맥에 잇는 여섯 자리 연결 코드를 만든다 (10분 뒤 만료)",
  usage: "soguem remote pair [--reset --confirm]",
  details: "코드는 만료 전까지 여러 기기가 쓸 수 있다. --reset 은 연결한 기기를 모두 끊고(쿠키 비밀키를 바꾼다) 남은 코드도 버린다 — --confirm 이 있어야 한다.",
  writesApp: true,
  flags: [{ name: "reset", type: "boolean", description: "연결을 모두 끊는다 (--confirm 필요)" }],
  examples: ["soguem remote pair", "soguem remote pair --reset --confirm"],
  async run(ctx) {
    if (ctx.flags.bool("reset")) {
      const value = await callRemote<AppRemoteStatus>(APP_OPERATIONS.remotePairReset, { confirm: confirmed(ctx) });
      emit({ label: "remote-pair-reset", data: value, compact: (d) => `폰 연결을 모두 끊었습니다.\n\n${statusText(d)}` }, ctx.out);
      return;
    }
    emit({ label: "remote-pair", data: await callRemote<AppRemotePair>(APP_OPERATIONS.remotePair), compact: pairText }, ctx.out);
  },
};

export const remoteNamespace: NamespaceDef = {
  name: "remote",
  summary: "폰 원격(PWA) — 상태·tailscale serve·연결 코드. 앱 없는 맥에서도 쓴다",
  commands: [status, serve, pair],
};
