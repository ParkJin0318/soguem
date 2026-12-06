import { z } from "zod";
import type { AppHost, AppModule } from "../../core/host/host.ts";
import type { RemoteListener } from "../../../shared/protocol/daemon.ts";
import { ShellProcessRunner } from "../../core/data/process-runner.ts";
import {
  REMOTE_INTENTS, REMOTE_PAIR_PATH, REMOTE_PORT, REMOTE_PUSH_PATHS, REMOTE_SOCKET_PATH, REMOTE_TOPIC, remoteAllowsIntent, remoteAllowsTopic,
  type RemotePairCode, type RemotePairState, type RemoteServe, type RemoteServeReply, type RemoteStatus, type RemoteTailscale,
} from "../../../shared/protocol/remote.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { APP_OPERATIONS, type AppRemotePair, type AppRemoteServe, type AppRemoteStatus } from "../../../tools/src/app/protocol.ts";
import { confirmOrPreview } from "../../core/gateway/gateway.ts";
import { gate } from "./gate.ts";
import { RemotePairing, needsPairing } from "./pairing.ts";
import { pwaAvailable, pwaRoot, servePwa } from "./pwa-files.ts";
import { PhonePush, deviceIdSchema, subscribeArgsSchema } from "./push.ts";
import { Tailscale } from "./tailscale.ts";
import type { Fetcher } from "./web-push.ts";
import { t } from "../../../shared/i18n.ts";

const REFRESH_MS = 60_000;

export interface RemoteOptions {
  tailscale?: Tailscale;
  pwaRoot?: string;
  port?: number;
  fetcher?: Fetcher;
}

const noArgs = z.object({}).optional();

const pairSchema = z.object({ code: z.string().max(20) });

const NO_STORE = { "Cache-Control": "no-store" };

function plain(text: string, status: number): Response {
  return new Response(text, { status, headers: { "Content-Type": "text/plain; charset=utf-8" } });
}

function listenErrorText({ port, detail }: { port: number; detail: string }): string {
  return t("Couldn't open port {port}. If another program is using this port, quit it. ({detail})", { port, detail });
}

function secureOrigin(request: Request): boolean {
  return new URL(request.url).hostname.endsWith(".ts.net") || request.headers.get("x-forwarded-proto") === "https";
}

const resubscribeSchema = z.object({
  oldEndpoint: z.string(),
  subscription: z.object({ endpoint: z.string().url(), keys: z.object({ p256dh: z.string().min(1), auth: z.string().min(1) }) }),
});

export function install(host: AppHost, options: RemoteOptions = {}): AppModule {
  const tailscale = options.tailscale ?? new Tailscale(new ShellProcessRunner());
  const root = options.pwaRoot ?? pwaRoot();
  const port = options.port ?? REMOTE_PORT;

  let listener: RemoteListener | undefined;
  let listenFailure: { port: number; detail: string } | undefined;
  let tailnet: RemoteTailscale = { installed: false, loggedIn: false, httpsEnabled: false, phones: [] };
  let serve: RemoteServe = { configured: false, funnel: false };
  let refreshing: Promise<RemoteStatus> | undefined;
  let timer: ReturnType<typeof setInterval> | undefined;
  let stopListening: (() => void) | undefined;
  let pairExpiry: ReturnType<typeof setTimeout> | undefined;

  const pairing = new RemotePairing({ store: host.store });

  const push = new PhonePush({
    store: host.store,
    changed: () => publish(),
    origin: () => serve.url,
    ...(options.fetcher !== undefined ? { fetcher: options.fetcher } : {}),
  });

  function allowedLogins(): string[] {
    const configured = host.settings.remoteAllowedLogins.map((login) => login.trim()).filter((login) => login !== "");
    if (configured.length > 0) return configured;
    return tailnet.loginName === undefined ? [] : [tailnet.loginName];
  }

  function status(): RemoteStatus {
    const code = pairing.current();
    return {
      listening: listener !== undefined,
      port: listener?.port ?? port,
      ...(listenFailure !== undefined ? { error: listenErrorText(listenFailure) } : {}),
      pwaAvailable: pwaAvailable(root),
      tailscale: tailnet,
      serve,
      allowedLogins: allowedLogins(),
      devices: push.devices(),
      ...(code !== undefined ? { pairing: code } : {}),
    };
  }

  function watchPairExpiry(): void {
    if (pairExpiry !== undefined) clearTimeout(pairExpiry);
    const current = pairing.current();
    pairExpiry = current === undefined ? undefined : setTimeout(() => {
      pairExpiry = undefined;
      publish();
    }, Math.max(0, Date.parse(current.expiresAt) - Date.now()) + 50);
  }

  function publish(): void {
    host.publish(REMOTE_TOPIC, status());
  }

  function admit(request: Request, upgrade: boolean): Response | undefined {
    const result = gate({ method: request.method, headers: request.headers, upgrade }, {
      allowedLogins: allowedLogins(),
      allowLocalhost: host.settings.remoteAllowLocalhost,
      funnelOn: serve.funnel,
      trustedHosts: tailnet.dnsName === undefined ? [] : [tailnet.dnsName],
    });
    if (!result.ok) return plain(result.reason, result.status);
    if (needsPairing(new URL(request.url).pathname, upgrade) && !pairing.authorized(request.headers.get("cookie"))) {
      return plain(t("This device isn't paired with the Mac yet. Create a pairing code in soguem Settings on the Mac and enter it here."), 401);
    }
    return undefined;
  }

  function listen(): void {
    if (listener !== undefined) return;
    try {
      listener = host.openRemote({
        port,
        socketPath: REMOTE_SOCKET_PATH,
        admit,
        allowsTopic: remoteAllowsTopic,
        allowsIntent: remoteAllowsIntent,
        serve: (request) => answer(request),
      });
      listenFailure = undefined;
    } catch (error) {
      listenFailure = { port, detail: errorMessage(error) };
    }
  }

  async function answer(request: Request): Promise<Response> {
    const path = new URL(request.url).pathname;
    if (path === REMOTE_PAIR_PATH && request.method === "GET") {
      const state: RemotePairState = { paired: pairing.authorized(request.headers.get("cookie")) };
      return Response.json(state, { headers: NO_STORE });
    }
    if (path === REMOTE_PAIR_PATH && request.method === "POST") {
      const body = pairSchema.safeParse(await request.json().catch(() => undefined));
      const result = body.success ? pairing.redeem(body.data.code.trim()) : "wrong";
      watchPairExpiry();
      publish();
      if (result !== "paired") return Response.json({ result }, { status: 403, headers: NO_STORE });
      return Response.json({ result }, { headers: { ...NO_STORE, "Set-Cookie": pairing.cookie(secureOrigin(request)) } });
    }
    if (path === REMOTE_PUSH_PATHS.key && request.method === "GET") {
      return Response.json({ publicKey: (await push.keys()).publicKey }, { headers: { "Cache-Control": "no-store" } });
    }
    if (path === REMOTE_PUSH_PATHS.resubscribe && request.method === "POST") {
      const body = resubscribeSchema.safeParse(await request.json().catch(() => undefined));
      if (!body.success) return Response.json({ ok: false }, { status: 400 });
      const ok = push.resubscribe(body.data.oldEndpoint, body.data.subscription);
      return Response.json({ ok }, { status: ok ? 200 : 404 });
    }
    return servePwa(root, request);
  }

  function refresh(): Promise<RemoteStatus> {
    refreshing ??= (async () => {
      listen();
      tailnet = await tailscale.status();
      serve = await tailscale.serveStatus(listener?.port ?? port);
      publish();
      return status();
    })().finally(() => {
      refreshing = undefined;
    });
    return refreshing;
  }

  host.intent(REMOTE_INTENTS.refresh, noArgs, () => refresh());
  host.intent(REMOTE_INTENTS.deviceRemove, z.object({ deviceId: deviceIdSchema }), ({ deviceId }) => push.remove(deviceId));
  host.intent(REMOTE_INTENTS.pushKey, noArgs, async () => ({ publicKey: (await push.keys()).publicKey }));
  host.intent(REMOTE_INTENTS.pushSubscribe, subscribeArgsSchema, (args) => push.subscribe(args));
  host.intent(REMOTE_INTENTS.pushTest, z.object({ deviceId: deviceIdSchema }), ({ deviceId }) => push.test(deviceId));
  host.intent(
    REMOTE_INTENTS.viewing, z.object({ deviceId: deviceIdSchema, sessionID: z.string().optional() }),
    ({ deviceId, sessionID }) => push.setViewing(deviceId, sessionID),
  );
  function pairStart(): RemotePairCode {
    const code = pairing.start();
    watchPairExpiry();
    publish();
    return code;
  }
  function pairReset(): RemoteStatus {
    pairing.reset();
    watchPairExpiry();
    listener?.stop();
    listener = undefined;
    listen();
    publish();
    return status();
  }
  async function registerServe(): Promise<RemoteServeReply> {
    const result = await tailscale.registerServe(listener?.port ?? port);
    serve = result.serve;
    const next = await refresh();
    return { ok: result.ok, output: result.output, status: next };
  }
  host.intent(REMOTE_INTENTS.pairStart, noArgs, pairStart);
  host.intent(REMOTE_INTENTS.pairReset, noArgs, pairReset);
  host.intent(REMOTE_INTENTS.serve, noArgs, registerServe);

  const confirmArgs = z.object({ confirm: z.boolean().optional() });
  const withoutCode = ({ pairing: code, ...rest }: RemoteStatus): AppRemoteStatus =>
    (code === undefined ? rest : { ...rest, pairing: { expiresAt: code.expiresAt } });
  host.cli(APP_OPERATIONS.remoteStatus, noArgs, async (): Promise<AppRemoteStatus> => withoutCode(await refresh()));
  host.cli(APP_OPERATIONS.remoteServe, confirmArgs, async ({ confirm }): Promise<AppRemoteServe> => {
    const target = `http://127.0.0.1:${listener?.port ?? port}`;
    confirmOrPreview(
      confirm, "tailscale serve 등록 — 이 맥의 https(443)를 폰 PWA 리스너로 넘긴다",
      `tailscale serve --bg --https=443 ${target}\n이 맥의 443 에 걸린 다른 serve 설정은 덮인다. 끄려면 tailscale serve --https=443 off`,
    );
    const reply = await registerServe();
    return { ...reply, status: withoutCode(reply.status) };
  });
  host.cli(APP_OPERATIONS.remotePair, noArgs, (): AppRemotePair => {
    const code = pairStart();
    return serve.url === undefined ? code : { ...code, url: serve.url };
  });
  host.cli(APP_OPERATIONS.remotePairReset, confirmArgs, ({ confirm }): AppRemoteStatus => {
    confirmOrPreview(confirm, "폰 연결을 모두 끊는다 — 연결한 기기는 새 코드로 다시 연결해야 한다");
    return withoutCode(pairReset());
  });

  return {
    name: "remote",

    bootstrapped(): void {
      stopListening = host.notifier.onSessionAttention((notice) => void push.notify(notice));
      listen();
      publish();
      void refresh();
      timer = setInterval(() => void refresh(), REFRESH_MS);
    },

    reload(): void {
      publish();
    },

    shutdown(): void {
      stopListening?.();
      stopListening = undefined;
      if (timer !== undefined) clearInterval(timer);
      timer = undefined;
      if (pairExpiry !== undefined) clearTimeout(pairExpiry);
      pairExpiry = undefined;
      listener?.stop();
      listener = undefined;
    },
  };
}
