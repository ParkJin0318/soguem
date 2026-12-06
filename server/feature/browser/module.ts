import { z } from "zod";
import type { AppHost, AppModule } from "../../core/host/host.ts";
import { ShellProcessRunner } from "../../core/data/process-runner.ts";
import { promptAsset, renderPrompt } from "../../../drivers/index.ts";
import type { SessionEngine } from "../../core/session/engine.ts";
import type { SessionContribution, SessionExtension, SessionExtensionContext } from "../../core/session/extensions.ts";
import { BROWSER_SCREEN_STREAM, browserAddress } from "../../../shared/protocol/browser.ts";
import { browserBinary, browserChrome, browserHome, browserProfile, browserSocketDirectory, browserStateRoot } from "./binary.ts";
import { BrowserCenter, type BrowserCenterInit } from "./center.ts";
import { BrowserCli, type BrowserRunning } from "./cli.ts";
import { browserGate } from "./gate.ts";
import { BROWSER_MCP_SERVER, browserAutoAllowed, browserMcpServer } from "./tools.ts";
import browserText from "./prompts/browser.md" with { type: "text" };
import { join } from "node:path";
import { t } from "../../../shared/i18n.ts";

export const BROWSER_MODULE = "browser";
const BROWSER_PROMPT = promptAsset("browser", browserText);
const VERIFY_PROMPT = "After you change something a user would see in a web app that has a dev server, verify it in the built-in browser before you report it done: preview_start, then browser_snapshot or browser_screenshot, and browser_console for errors. Say what you checked.";

const NOT_INSTALLED_PROMPT = "This app has a built-in browser panel, but it is not installed yet. If the user asks you to use or operate a browser, or to open or check a web page, tell them to install it first (Settings, readiness section, the agent-browser row's Install button) instead of driving another browser, unless they ask for their own browser window. A web fetch tool is still fine for reading a page's text.";

const DOMAINS_ROW = "preview-domains";
const domainsSchema = z.object({ id: z.string(), hosts: z.array(z.string()) });

export interface BrowserSeams {
  cli: BrowserRunning;
  readiness: BrowserCenterInit["readiness"];
  connect: NonNullable<BrowserCenterInit["connect"]>;
}

export class BrowserExtension implements SessionExtension {
  readonly name = BROWSER_MODULE;

  constructor(private readonly center: BrowserCenter, private readonly engine: Pick<SessionEngine, "previews">) {}

  contribute(context: SessionExtensionContext): SessionContribution {
    const sessionID = context.sessionID;
    if (sessionID === undefined) return {};
    if (!this.center.available()) return { systemPrompt: NOT_INSTALLED_PROMPT };
    const verify = this.engine.previews.autoVerify(sessionID);
    return {
      mcpServers: { [BROWSER_MCP_SERVER]: browserMcpServer(sessionID, this.center) },
      gates: [browserGate(sessionID, this.center)],
      autoAllowWhen: (name, input) => browserAutoAllowed(sessionID, this.center, name, input),
      systemPrompt: verify ? `${renderPrompt(BROWSER_PROMPT)} ${VERIFY_PROMPT}` : renderPrompt(BROWSER_PROMPT),
    };
  }

  retain(ids: ReadonlySet<string>): void {
    this.center.retain(ids);
  }
}

export function install(host: AppHost, engine: SessionEngine, seams: Partial<BrowserSeams> = {}): AppModule {
  const dataDirectory = host.dataDirectory;
  const state = dataDirectory === undefined ? "" : browserStateRoot(dataDirectory);
  const socketDirectory = dataDirectory === undefined ? "" : browserSocketDirectory(dataDirectory);
  const center = new BrowserCenter({
    cli: seams.cli ?? new BrowserCli({
      binary: () => (dataDirectory === undefined ? undefined : browserBinary(dataDirectory)),
      chrome: () => (dataDirectory === undefined ? undefined : browserChrome(dataDirectory)),
      home: dataDirectory === undefined ? "" : browserHome(dataDirectory),
      cwd: state,
      socketDirectory,
      runner: new ShellProcessRunner(),
    }),
    readiness: seams.readiness ?? (() => ({
      binary: dataDirectory !== undefined && browserBinary(dataDirectory) !== undefined,
      chrome: dataDirectory !== undefined && browserChrome(dataDirectory) !== undefined,
    })),
    publish: (topic, value) => host.publish(topic, value),
    emit: (topic, value) => host.emit(topic, value),
    profile: dataDirectory === undefined ? "" : browserProfile(dataDirectory),
    shots: join(state, "shots"),
    socketDirectory,
    domains: {
      load: () => host.store.fetch("setting", DOMAINS_ROW, domainsSchema)?.hosts ?? [],
      save: (hosts) => host.store.upsert("setting", { id: DOMAINS_ROW, hosts }),
    },
    ...(seams.connect !== undefined ? { connect: seams.connect } : {}),
  });
  const opener = (sessionID: string, url: string): boolean => {
    if (!center.available()) return false;
    void center.open(sessionID, url, { reveal: true }).catch(() => undefined);
    return true;
  };

  host.intent("browser.refresh", z.unknown(), () => center.refreshStatus());
  host.intent("browser.navigate", z.object({ id: z.string(), url: z.string() }), async ({ id, url }) => {
    const target = browserAddress(url);
    if (target === null) throw new Error(t("Can't open this address: {url}", { url }));
    succeed(await center.open(id, target));
    return null;
  });
  host.intent("browser.history", z.object({ id: z.string(), action: z.enum(["back", "forward", "reload"]) }), async ({ id, action }) => {
    succeed(await center.run(id, [action]));
    return null;
  });
  host.intent("browser.tab.new", z.object({ id: z.string(), url: z.string().optional() }), async ({ id, url }) => {
    const target = url === undefined ? "about:blank" : browserAddress(url);
    if (target === null) throw new Error(t("Can't open this address: {url}", { url }));
    succeed(await center.open(id, target, { newTab: true }));
    return null;
  });
  host.intent("browser.tab.select", z.object({ id: z.string(), tab: z.string() }), async ({ id, tab }) => {
    succeed(await center.select(id, tab));
    return null;
  });
  host.intent("browser.tab.close", z.object({ id: z.string(), tab: z.string() }), async ({ id, tab }) => {
    succeed(await center.closeTab(id, tab));
    return null;
  });
  host.intent("browser.viewport", z.object({ id: z.string(), width: z.number().int().min(200).max(4000), height: z.number().int().min(200).max(4000), scale: z.number().min(1).max(3) }), ({ id, width, height, scale }) => {
    center.setViewport(id, { width, height, scale });
    return null;
  });
  host.intent("browser.pick", z.object({ id: z.string() }), ({ id }) => center.pick(id));
  host.intent("browser.allowDomain", z.object({ host: z.string(), allow: z.boolean() }), ({ host: domain, allow }) => {
    center.allowDomain(domain, allow);
    return null;
  });
  host.stream(BROWSER_SCREEN_STREAM, (params, peer) => center.openScreen(params, peer));

  return {
    name: BROWSER_MODULE,
    bootstrapped(): void {
      void center.sweep().catch(() => undefined).then(() => center.refreshStatus());
    },
    assembled(): void {
      engine.extend(new BrowserExtension(center, engine));
      engine.previews.setOpener(opener);
      center.refreshStatus();
    },
    async shutdown(): Promise<void> {
      engine.unextend(BROWSER_MODULE);
      engine.previews.setOpener(undefined);
      await center.close();
    },
  };
}

function succeed(reply: { success: boolean; error?: string }): void {
  if (!reply.success) throw new Error(reply.error ?? t("The browser didn't respond."));
}
