import { createHash, randomUUID } from "node:crypto";
import { mkdirSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import {
  BROWSER_DOMAINS_TOPIC, BROWSER_STATUS_TOPIC, browserFrame, browserOpenTopic, browserSessionTopic, hostOf, isLoopbackHost, isTrustedURL, parseBrowserInput,
  type BrowserInput, type BrowserPickedElement, type BrowserSessionValue, type BrowserStatusValue, type BrowserTabView,
} from "../../../shared/protocol/browser.ts";
import type { StreamPeer, StreamSession } from "../../../shared/protocol/daemon.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { BrowserUnavailable, field, isNumber, isString, type BrowserEnvelope, type BrowserRunning } from "./cli.ts";
import { AGENT_BROWSER_VERSION } from "./binary.ts";
import { t } from "../../../shared/i18n.ts";

export const HOST_SESSION = "host";
const PICK_TIMEOUT_MS = 120_000;
const PICK_POLL_MS = 250;
const FRAME_BACKLOG = 4_000_000;
const VIEWPORT_SETTLE_MS = 150;

export function sessionName(sessionID: string): string {
  return `s${createHash("sha1").update(sessionID).digest("hex").slice(0, 10)}`;
}

export interface TabRecord {
  targetId: string;
  tabId: string;
  title: string;
  url: string;
  active: boolean;
}

export interface BrowserStreamSocket {
  onmessage: ((event: { data: unknown }) => void) | null;
  onclose: (() => void) | null;
  onopen: (() => void) | null;
  send(text: string): void;
  close(): void;
}

export interface BrowserCenterInit {
  cli: BrowserRunning;
  publish(topic: string, value: unknown): void;
  emit(topic: string, value: unknown): void;
  readiness(): { binary: boolean; chrome: boolean };
  profile: string;
  shots: string;
  socketDirectory: string;
  domains: { load(): string[]; save(hosts: string[]): void };
  connect?: (url: string) => BrowserStreamSocket;
  timeouts?: { pickMs?: number; pollMs?: number; viewportMs?: number };
}

interface Viewport { width: number; height: number; scale: number }

interface SessionState {
  id: string;
  name: string;
  owned: Set<string>;
  tabs: TabRecord[];
  starting: boolean;
  error?: string;
  viewport?: Viewport;
  viewportTimer?: ReturnType<typeof setTimeout>;
  live?: string;
  queue: Promise<unknown>;
  relay?: Relay;
  pickGeneration: number;
  disposed: boolean;
}

interface Host { cdp: string; targetId?: string }

const PICK_INSTALL = `(() => {
  const previous = window.__soguemPickStop; if (previous) previous();
  const box = document.createElement('div');
  box.style.cssText = 'position:fixed;pointer-events:none;z-index:2147483647;border:2px solid #d97757;background:rgba(217,119,87,.12);border-radius:3px;transition:all .05s;left:-9999px';
  document.documentElement.appendChild(box);
  const selectorOf = (element) => {
    if (element.id) return '#' + CSS.escape(element.id);
    const parts = [];
    let node = element;
    while (node && node.nodeType === 1 && parts.length < 5) {
      let part = node.tagName.toLowerCase();
      if (node.getAttribute('data-testid')) { parts.unshift(part + '[data-testid="' + node.getAttribute('data-testid') + '"]'); break; }
      const parent = node.parentElement;
      if (parent) { const same = [...parent.children].filter((child) => child.tagName === node.tagName); if (same.length > 1) part += ':nth-of-type(' + (same.indexOf(node) + 1) + ')'; }
      parts.unshift(part);
      node = parent;
    }
    return parts.join(' > ');
  };
  const move = (event) => { const r = event.target.getBoundingClientRect(); Object.assign(box.style, { left: r.left + 'px', top: r.top + 'px', width: r.width + 'px', height: r.height + 'px' }); };
  const stop = (result) => { document.removeEventListener('mousemove', move, true); document.removeEventListener('click', click, true); document.removeEventListener('mousedown', swallow, true); document.removeEventListener('keydown', key, true); box.remove(); window.__soguemPickStop = undefined; window.__soguemPick = result; };
  const swallow = (event) => { event.preventDefault(); event.stopPropagation(); };
  const click = (event) => { swallow(event); const element = event.target; stop({ state: 'done', value: { selector: selectorOf(element), html: element.outerHTML.slice(0, 2000), text: (element.innerText || '').slice(0, 400) } }); };
  const key = (event) => { if (event.key === 'Escape') { swallow(event); stop({ state: 'cancel' }); } };
  document.addEventListener('mousemove', move, true);
  document.addEventListener('mousedown', swallow, true);
  document.addEventListener('click', click, true);
  document.addEventListener('keydown', key, true);
  window.__soguemPick = { state: 'picking' };
  window.__soguemPickStop = () => stop({ state: 'cancel' });
  return true;
})()`;

const PICK_POLL = `(() => { const pick = window.__soguemPick; if (!pick) return { state: 'gone' }; if (pick.state !== 'picking') delete window.__soguemPick; return pick; })()`;
const PICK_STOP = `(() => { if (window.__soguemPickStop) window.__soguemPickStop(); delete window.__soguemPick; return true; })()`;

function hostGone(reply: BrowserEnvelope): boolean {
  return !reply.success && /CDP connection failed|CDP WebSocket connect failed|Connection refused|Browser not launched|browser has disconnected/i.test(reply.error ?? "");
}

function tabGone(reply: BrowserEnvelope): boolean {
  return !reply.success && (reply.code === "tab_gone" || /^tab_gone\b/.test(reply.error ?? ""));
}

function readTabs(value: unknown): TabRecord[] {
  if (!Array.isArray(value)) return [];
  return value.flatMap((entry): TabRecord[] => {
    if (typeof entry !== "object" || entry === null) return [];
    const { targetId, tabId, title, url, active, type } = entry as Record<string, unknown>;
    if (typeof targetId !== "string" || typeof tabId !== "string") return [];
    if (type !== undefined && type !== "page") return [];
    return [{ targetId, tabId, title: typeof title === "string" ? title : "", url: typeof url === "string" ? url : "", active: active === true }];
  });
}

const tabNumber = (tab: TabRecord): number => Number.parseInt(tab.tabId.replace(/^\D+/, ""), 10) || 0;

export class BrowserCenter {
  private host: Host | undefined;
  private hostLaunch: Promise<Host> | undefined;
  private failure: string | undefined;
  private readonly sessions = new Map<string, SessionState>();
  private domainList: string[];
  private closed = false;

  constructor(private readonly init: BrowserCenterInit) {
    this.domainList = init.domains.load();
  }

  status(): BrowserStatusValue {
    const ready = this.init.readiness();
    const install = (): string => t("Install the built-in browser from the setup status in Settings.");
    if (!ready.binary) return { state: "missing", title: t("agent-browser isn't installed"), detail: install() };
    if (!ready.chrome) return { state: "missing", title: t("Chrome for Testing isn't installed"), detail: install() };
    if (this.failure !== undefined) return { state: "failed", title: t("Couldn't start the browser"), detail: this.failure, version: AGENT_BROWSER_VERSION };
    return { state: "ready", version: AGENT_BROWSER_VERSION };
  }

  available(): boolean {
    return this.status().state !== "missing";
  }

  refreshStatus(): BrowserStatusValue {
    this.failure = undefined;
    const status = this.status();
    this.init.publish(BROWSER_STATUS_TOPIC, status);
    this.init.publish(BROWSER_DOMAINS_TOPIC, { hosts: this.domainList });
    return status;
  }

  domains(): readonly string[] {
    return this.domainList;
  }

  allowDomain(host: string, allow: boolean): void {
    const normalized = host.trim().toLowerCase();
    if (normalized === "" || isLoopbackHost(normalized)) return;
    const hosts = new Set(this.domainList);
    if (allow) hosts.add(normalized);
    else hosts.delete(normalized);
    this.domainList = [...hosts].sort();
    this.init.domains.save(this.domainList);
    this.init.publish(BROWSER_DOMAINS_TOPIC, { hosts: this.domainList });
    for (const state of this.sessions.values()) this.publish(state);
  }

  trusted(sessionID: string): boolean {
    const active = this.activeTab(sessionID);
    return active === undefined || isTrustedURL(active.url, this.domainList);
  }

  trustedURL(url: string): boolean {
    return isTrustedURL(url, this.domainList);
  }

  tabs(sessionID: string): readonly TabRecord[] {
    return this.sessions.get(sessionID)?.tabs ?? [];
  }

  activeTab(sessionID: string): TabRecord | undefined {
    const tabs = this.tabs(sessionID);
    return tabs.find((tab) => tab.active) ?? tabs.at(-1);
  }

  session(sessionID: string): BrowserSessionValue {
    const state = this.sessions.get(sessionID);
    if (state === undefined) return { tabs: [], starting: false, trusted: true };
    return this.view(state);
  }

  retain(ids: ReadonlySet<string>): void {
    for (const [id, state] of [...this.sessions]) {
      if (ids.has(id)) continue;
      this.sessions.delete(id);
      void this.dispose(state);
    }
  }

  async sweep(): Promise<void> {
    if (this.init.readiness().binary) {
      try {
        await this.init.cli.run(["close", "--all"], { timeout: 30 });
      } catch {
      }
    }
    if (this.init.socketDirectory !== "") rmSync(this.init.socketDirectory, { recursive: true, force: true });
  }

  async close(): Promise<void> {
    this.closed = true;
    for (const state of this.sessions.values()) {
      state.disposed = true;
      state.relay?.stop();
      if (state.viewportTimer !== undefined) clearTimeout(state.viewportTimer);
    }
    this.sessions.clear();
    this.host = undefined;
    await this.sweep();
  }

  run(sessionID: string, args: readonly string[], options: { timeout?: number; needsTab?: boolean; refresh?: boolean } = {}): Promise<BrowserEnvelope> {
    const state = this.state(sessionID);
    return this.lock(state, async () => {
      const reply = await this.attempt(state, args, options.timeout, options.needsTab ?? true);
      if (options.refresh !== false) await this.refreshTabs(state).catch(() => undefined);
      return reply;
    });
  }

  async open(sessionID: string, url: string, options: { newTab?: boolean; reveal?: boolean } = {}): Promise<BrowserEnvelope> {
    const state = this.state(sessionID);
    const reply = await this.lock(state, async () => {
      const result = options.newTab === true || state.owned.size === 0
        ? await this.newTab(state, url)
        : await this.attempt(state, ["open", "--", url], undefined, true);
      await this.refreshTabs(state).catch(() => undefined);
      return result;
    });
    if (reply.success && options.reveal === true) this.init.emit(browserOpenTopic(sessionID), null);
    return reply;
  }

  select(sessionID: string, tab: string): Promise<BrowserEnvelope> {
    const state = this.state(sessionID);
    return this.lock(state, async () => {
      const record = this.ownedTab(state, tab);
      const reply = await this.attempt(state, ["tab", record.tabId], undefined, false);
      await this.refreshTabs(state).catch(() => undefined);
      return reply;
    });
  }

  closeTab(sessionID: string, tab: string): Promise<BrowserEnvelope> {
    const state = this.state(sessionID);
    return this.lock(state, async () => {
      const record = this.ownedTab(state, tab);
      const reply = await this.attempt(state, ["tab", "close", record.tabId], undefined, false);
      if (reply.success) {
        state.owned.delete(record.targetId);
        state.tabs = state.tabs.filter((each) => each.targetId !== record.targetId);
        const next = state.tabs.at(-1);
        if (record.active && next !== undefined) await this.attempt(state, ["tab", next.tabId], undefined, false);
      }
      await this.refreshTabs(state).catch(() => undefined);
      return reply;
    });
  }

  setViewport(sessionID: string, viewport: Viewport, settle = false): void {
    const state = this.state(sessionID);
    state.viewport = viewport;
    if (state.viewportTimer !== undefined) clearTimeout(state.viewportTimer);
    const apply = () => {
      state.viewportTimer = undefined;
      if (state.disposed || state.owned.size === 0) return;
      void this.lock(state, () => this.attempt(state, viewportArgs(viewport), undefined, false)).catch(() => undefined);
    };
    if (settle) state.viewportTimer = setTimeout(apply, this.init.timeouts?.viewportMs ?? VIEWPORT_SETTLE_MS);
    else apply();
  }

  async pick(sessionID: string): Promise<BrowserPickedElement | null> {
    const state = this.state(sessionID);
    const generation = state.pickGeneration += 1;
    const installed = await this.run(sessionID, ["eval", PICK_INSTALL], { refresh: false });
    if (!installed.success) throw new Error(installed.error ?? t("Couldn't start picking an element."));
    const deadline = Date.now() + (this.init.timeouts?.pickMs ?? PICK_TIMEOUT_MS);
    while (Date.now() < deadline && generation === state.pickGeneration && !state.disposed) {
      await new Promise((done) => setTimeout(done, this.init.timeouts?.pollMs ?? PICK_POLL_MS));
      const polled = await this.run(sessionID, ["eval", PICK_POLL], { refresh: false });
      const result = polled.success ? field(polled, "result", (value): value is { state?: string; value?: unknown } => typeof value === "object" && value !== null) : undefined;
      if (result === undefined || result.state === "gone" || result.state === "cancel") return null;
      if (result.state === "done") {
        const value = result.value as Partial<BrowserPickedElement> | undefined;
        return {
          url: this.activeTab(sessionID)?.url ?? "",
          selector: typeof value?.selector === "string" ? value.selector : "",
          html: typeof value?.html === "string" ? value.html : "",
          text: typeof value?.text === "string" ? value.text : "",
        };
      }
    }
    await this.run(sessionID, ["eval", PICK_STOP], { refresh: false }).catch(() => undefined);
    return null;
  }

  async screenshot(sessionID: string, options: { full?: boolean; annotate?: boolean } = {}): Promise<{ reply: BrowserEnvelope; image?: string }> {
    mkdirSync(this.init.shots, { recursive: true });
    const path = join(this.init.shots, `${randomUUID()}.png`);
    try {
      const reply = await this.run(sessionID, ["screenshot", path, ...(options.full === true ? ["--full"] : []), ...(options.annotate === true ? ["--annotate"] : [])], { refresh: false });
      if (!reply.success) return { reply };
      return { reply, image: readFileSync(path).toString("base64") };
    } finally {
      rmSync(path, { force: true });
    }
  }

  async openScreen(params: Readonly<Record<string, string>>, peer: StreamPeer): Promise<StreamSession> {
    const sessionID = params.session ?? "";
    const state = this.sessions.get(sessionID);
    if (state === undefined || state.disposed) throw new Error(t("This session has no browser."));
    const relay = state.relay ??= new Relay(this, state, this.init.connect ?? defaultConnect);
    relay.add(peer);
    return {
      message: (text) => {
        const input = parseBrowserInput(text);
        if (input !== null) this.input(state, input);
      },
      close: () => relay.remove(peer),
    };
  }

  async streamPort(state: SessionState): Promise<number | undefined> {
    const reply = await this.lock(state, () => this.attempt(state, ["stream", "status"], undefined, true));
    let port = reply.success && field(reply, "enabled", (value): value is boolean => value === true) === true ? field(reply, "port", isNumber) : undefined;
    if (port === undefined) {
      const enabled = await this.lock(state, () => this.attempt(state, ["stream", "enable"], undefined, true));
      port = enabled.success ? field(enabled, "port", isNumber) : undefined;
    }
    return port;
  }

  applyTabs(state: SessionState, raw: unknown): void {
    this.adopt(state, readTabs(raw));
    this.publish(state);
    const host = this.host;
    const active = state.tabs.find((tab) => tab.active);
    if (host !== undefined && active !== undefined && active.targetId !== state.live) {
      void this.lock(state, () => this.keepLive(state, host)).catch(() => undefined);
    }
  }

  applyURL(state: SessionState, url: string): void {
    const active = state.tabs.find((tab) => tab.active);
    if (active === undefined || active.url === url) return;
    active.url = url;
    this.publish(state);
  }

  private input(state: SessionState, input: BrowserInput): void {
    if (input.type === "viewport") {
      this.setViewport(state.id, { width: input.width, height: input.height, scale: input.scale }, true);
      return;
    }
    state.relay?.forward(input);
  }

  private state(sessionID: string): SessionState {
    if (this.closed) throw new Error(t("The browser has shut down."));
    let state = this.sessions.get(sessionID);
    if (state === undefined) {
      state = { id: sessionID, name: sessionName(sessionID), owned: new Set(), tabs: [], starting: false, queue: Promise.resolve(), pickGeneration: 0, disposed: false };
      this.sessions.set(sessionID, state);
    }
    return state;
  }

  private lock<T>(state: SessionState, work: () => Promise<T>): Promise<T> {
    const next = state.queue.then(work, work);
    state.queue = next.catch(() => undefined);
    return next;
  }

  private ownedTab(state: SessionState, tab: string): TabRecord {
    const record = state.tabs.find((each) => each.targetId === tab || each.tabId === tab);
    if (record === undefined) throw new Error(`이 세션의 탭이 아닙니다: ${tab}. browser_tabs 로 탭을 다시 읽어 주십시오.`);
    return record;
  }

  private sessionArgs(state: SessionState, host: Host, args: readonly string[]): string[] {
    return ["--session", state.name, "--cdp", host.cdp, "--pin-tab", ...args];
  }

  private async attempt(state: SessionState, args: readonly string[], timeout: number | undefined, needsTab: boolean, retried = false): Promise<BrowserEnvelope> {
    const host = await this.hostFor(state);
    if (needsTab && state.owned.size === 0) {
      const opened = await this.newTabWith(state, host, "about:blank");
      if (!opened.success && !retried && hostGone(opened)) {
        this.dropHost();
        return this.attempt(state, args, timeout, needsTab, true);
      }
      if (!opened.success) return opened;
    }
    const reply = await this.init.cli.run(this.sessionArgs(state, host, args), timeout === undefined ? {} : { timeout });
    if (reply.success || retried) return reply;
    if (hostGone(reply)) {
      this.dropHost();
      return this.attempt(state, args, timeout, needsTab, true);
    }
    if (tabGone(reply)) {
      await this.rebind(state, host);
      if (!needsTab && state.owned.size === 0) return reply;
      return this.attempt(state, args, timeout, needsTab, true);
    }
    return reply;
  }

  private async newTab(state: SessionState, url: string): Promise<BrowserEnvelope> {
    const host = await this.hostFor(state);
    const reply = await this.newTabWith(state, host, url);
    if (!reply.success && hostGone(reply)) {
      this.dropHost();
      return this.newTabWith(state, await this.hostFor(state), url);
    }
    return reply;
  }

  private async newTabWith(state: SessionState, host: Host, url: string): Promise<BrowserEnvelope> {
    const reply = await this.init.cli.run(this.sessionArgs(state, host, ["tab", "new", "--", url]));
    const targetId = reply.success ? field(reply, "targetId", isString) : undefined;
    if (targetId !== undefined) {
      state.owned.add(targetId);
      const tabId = field(reply, "tabId", isString) ?? "";
      state.tabs = [...state.tabs.map((tab) => ({ ...tab, active: false })), { targetId, tabId, title: "", url: field(reply, "url", isString) ?? url, active: true }];
      if (state.viewport !== undefined) await this.init.cli.run(this.sessionArgs(state, host, viewportArgs(state.viewport))).catch(() => undefined);
      this.publish(state);
    }
    return reply;
  }

  private async rebind(state: SessionState, host: Host): Promise<void> {
    const listed = await this.init.cli.run(this.sessionArgs(state, host, ["tab", "list"]));
    const alive = readTabs(listed.success ? field(listed, "tabs", Array.isArray) : undefined).filter((tab) => state.owned.has(tab.targetId));
    state.owned = new Set(alive.map((tab) => tab.targetId));
    state.tabs = alive;
    const next = alive.at(-1);
    if (next !== undefined) await this.init.cli.run(this.sessionArgs(state, host, ["tab", next.tabId]));
    this.publish(state);
  }

  private async refreshTabs(state: SessionState): Promise<void> {
    const host = this.host;
    if (state.owned.size === 0 || host === undefined) {
      this.publish(state);
      return;
    }
    const listed = await this.init.cli.run(this.sessionArgs(state, host, ["tab", "list"]));
    if (listed.success) this.adopt(state, readTabs(field(listed, "tabs", Array.isArray)));
    this.publish(state);
    await this.keepLive(state, host);
  }

  private async keepLive(state: SessionState, host: Host): Promise<void> {
    const active = state.tabs.find((tab) => tab.active);
    if (active === undefined || active.targetId === state.live) return;
    const previous = state.tabs.find((tab) => tab.targetId === state.live);
    const reply = await this.init.cli.run(this.sessionArgs(state, host, ["tab", "keep", "live", active.tabId]));
    if (!reply.success) return;
    state.live = active.targetId;
    if (previous !== undefined) await this.init.cli.run(this.sessionArgs(state, host, ["tab", "keep", "throttled", previous.tabId])).catch(() => undefined);
  }

  private adopt(state: SessionState, listed: readonly TabRecord[]): void {
    const others = new Set<string>();
    for (const other of this.sessions.values()) if (other !== state) for (const id of other.owned) others.add(id);
    for (const tab of listed) {
      if (!tab.active || state.owned.has(tab.targetId) || others.has(tab.targetId) || tab.targetId === this.host?.targetId) continue;
      state.owned.add(tab.targetId);
    }
    const alive = new Set(listed.map((tab) => tab.targetId));
    for (const id of [...state.owned]) if (!alive.has(id)) state.owned.delete(id);
    state.tabs = listed.filter((tab) => state.owned.has(tab.targetId)).sort((a, b) => tabNumber(a) - tabNumber(b));
  }

  private async hostFor(state: SessionState): Promise<Host> {
    if (this.host !== undefined) return this.host;
    state.starting = true;
    this.publish(state);
    try {
      const host = await this.ensureHost();
      state.error = undefined;
      return host;
    } catch (error) {
      state.error = errorMessage(error);
      throw error;
    } finally {
      state.starting = false;
      this.publish(state);
    }
  }

  private async ensureHost(): Promise<Host> {
    if (this.host !== undefined) return this.host;
    this.hostLaunch ??= (async () => {
      mkdirSync(this.init.profile, { recursive: true });
      mkdirSync(this.init.socketDirectory, { recursive: true, mode: 0o700 });
      const opened = await this.init.cli.run(
        ["--session", HOST_SESSION, "--profile", this.init.profile, "--idle-timeout", "0", "--hide-scrollbars", "false", "open", "--", "about:blank"],
        { timeout: 90 },
      );
      if (!opened.success) throw new Error(opened.error ?? t("Couldn't start the browser."));
      const address = await this.init.cli.run(["--session", HOST_SESSION, "get", "cdp-url"]);
      const cdp = address.success ? field(address, "cdpUrl", isString) : undefined;
      if (cdp === undefined) throw new Error(address.error ?? t("Couldn't read the browser's CDP address."));
      const targetId = field(opened, "targetId", isString);
      return { cdp, ...(targetId !== undefined ? { targetId } : {}) };
    })();
    try {
      const host = await this.hostLaunch;
      this.host = host;
      if (this.failure !== undefined) {
        this.failure = undefined;
        this.init.publish(BROWSER_STATUS_TOPIC, this.status());
      }
      return host;
    } catch (error) {
      if (!(error instanceof BrowserUnavailable)) {
        this.failure = errorMessage(error);
        this.init.publish(BROWSER_STATUS_TOPIC, this.status());
      }
      throw error;
    } finally {
      this.hostLaunch = undefined;
    }
  }

  private dropHost(): void {
    this.host = undefined;
    for (const state of this.sessions.values()) {
      state.owned.clear();
      state.tabs = [];
      state.live = undefined;
      state.relay?.reconnect();
      this.publish(state);
    }
  }

  private async dispose(state: SessionState): Promise<void> {
    state.disposed = true;
    state.pickGeneration += 1;
    state.relay?.stop();
    if (state.viewportTimer !== undefined) clearTimeout(state.viewportTimer);
    await this.lock(state, async () => {
      const host = this.host;
      if (host !== undefined) {
        for (const tab of [...state.tabs].reverse()) {
          await this.init.cli.run(this.sessionArgs(state, host, ["tab", "close", tab.tabId])).catch(() => undefined);
        }
      }
      await this.init.cli.run(["--session", state.name, "close"]).catch(() => undefined);
    }).catch(() => undefined);
    try {
      for (const name of readdirSync(this.init.socketDirectory)) {
        if (name.startsWith(`${state.name}.`)) rmSync(join(this.init.socketDirectory, name), { force: true });
      }
    } catch {
    }
  }

  private view(state: SessionState): BrowserSessionValue {
    const active = state.tabs.find((tab) => tab.active) ?? state.tabs.at(-1);
    const host = active === undefined ? undefined : hostOf(active.url);
    const tabs: BrowserTabView[] = state.tabs.map((tab) => ({ id: tab.targetId, title: tab.title, url: tab.url, active: tab === active }));
    return {
      tabs, starting: state.starting,
      trusted: active === undefined || isTrustedURL(active.url, this.domainList),
      ...(host !== undefined && !isLoopbackHost(host) ? { host } : {}),
      ...(state.error !== undefined ? { error: state.error } : {}),
    };
  }

  private publish(state: SessionState): void {
    if (state.disposed) return;
    this.init.publish(browserSessionTopic(state.id), this.view(state));
  }
}

function viewportArgs(viewport: Viewport): string[] {
  return ["set", "viewport", String(Math.round(viewport.width)), String(Math.round(viewport.height)), String(viewport.scale)];
}

function defaultConnect(url: string): BrowserStreamSocket {
  return new WebSocket(url) as unknown as BrowserStreamSocket;
}

class Relay {
  private readonly viewers = new Set<StreamPeer>();
  private socket: BrowserStreamSocket | undefined;
  private connecting = false;
  private stopped = false;
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(private readonly center: BrowserCenter, private readonly state: SessionState, private readonly connect: (url: string) => BrowserStreamSocket) {}

  add(peer: StreamPeer): void {
    this.stopped = false;
    this.viewers.add(peer);
    void this.ensure();
  }

  remove(peer: StreamPeer): void {
    this.viewers.delete(peer);
    if (this.viewers.size === 0) this.stop();
  }

  stop(): void {
    this.stopped = true;
    if (this.timer !== undefined) clearTimeout(this.timer);
    this.timer = undefined;
    const socket = this.socket;
    this.socket = undefined;
    if (socket !== undefined) {
      socket.onclose = null;
      socket.onmessage = null;
      socket.close();
    }
  }

  reconnect(): void {
    const socket = this.socket;
    this.socket = undefined;
    if (socket !== undefined) {
      socket.onclose = null;
      socket.close();
    }
    if (this.viewers.size > 0 && !this.stopped) this.later();
  }

  forward(input: BrowserInput): void {
    const socket = this.socket;
    if (socket === undefined) return;
    const message = upstream(input);
    if (message !== undefined) socket.send(JSON.stringify(message));
  }

  private later(): void {
    if (this.timer !== undefined) return;
    this.timer = setTimeout(() => {
      this.timer = undefined;
      void this.ensure();
    }, 1_000);
  }

  private async ensure(): Promise<void> {
    if (this.socket !== undefined || this.connecting || this.stopped || this.state.disposed) return;
    this.connecting = true;
    let port: number | undefined;
    try {
      port = await this.center.streamPort(this.state);
    } catch (error) {
      this.notify({ type: "error", message: errorMessage(error) });
    } finally {
      this.connecting = false;
    }
    if (port === undefined || this.stopped || this.state.disposed) {
      if (!this.stopped) this.later();
      return;
    }
    const socket = this.connect(`ws://127.0.0.1:${port}/?maxFps=30`);
    this.socket = socket;
    socket.onmessage = (event) => this.receive(event.data);
    socket.onclose = () => {
      if (this.socket !== socket) return;
      this.socket = undefined;
      if (!this.stopped && this.viewers.size > 0) this.later();
    };
  }

  private receive(data: unknown): void {
    if (typeof data !== "string") return;
    let message: Record<string, unknown>;
    try {
      message = JSON.parse(data) as Record<string, unknown>;
    } catch {
      return;
    }
    switch (message.type) {
      case "frame": {
        if (typeof message.data !== "string") return;
        const metadata = (message.metadata ?? {}) as { deviceWidth?: unknown; deviceHeight?: unknown };
        const width = typeof metadata.deviceWidth === "number" ? Math.round(metadata.deviceWidth) : 0;
        const height = typeof metadata.deviceHeight === "number" ? Math.round(metadata.deviceHeight) : 0;
        let bytes: Uint8Array | undefined;
        for (const viewer of this.viewers) {
          if (viewer.buffered() > FRAME_BACKLOG) continue;
          bytes ??= browserFrame(width, height, Buffer.from(message.data, "base64"));
          viewer.send(bytes);
        }
        return;
      }
      case "tabs":
        this.center.applyTabs(this.state, message.tabs);
        return;
      case "url":
        if (typeof message.url === "string") this.center.applyURL(this.state, message.url);
        return;
      case "clipboard":
        if (typeof message.text === "string") this.notify({ type: "clipboard", text: message.text });
        else if (typeof message.error === "string") this.notify({ type: "error", message: message.error });
        return;
      default:
        return;
    }
  }

  private notify(notice: { type: "clipboard"; text: string } | { type: "error"; message: string }): void {
    const text = JSON.stringify(notice);
    for (const viewer of this.viewers) viewer.sendText(text);
  }
}

export function upstream(input: BrowserInput): Record<string, unknown> | undefined {
  switch (input.type) {
    case "mouse":
      return {
        type: "input_mouse", eventType: input.event, x: input.x, y: input.y,
        ...(input.button !== undefined ? { button: input.button } : {}),
        ...(input.buttons !== undefined ? { buttons: input.buttons } : {}),
        ...(input.clickCount !== undefined ? { clickCount: input.clickCount } : {}),
        ...(input.deltaX !== undefined ? { deltaX: input.deltaX } : {}),
        ...(input.deltaY !== undefined ? { deltaY: input.deltaY } : {}),
        modifiers: input.modifiers ?? 0,
      };
    case "key":
      return {
        type: "input_keyboard", eventType: input.event, key: input.key, code: input.code,
        ...(input.text !== undefined ? { text: input.text } : {}),
        windowsVirtualKeyCode: input.keyCode, modifiers: input.modifiers ?? 0,
        ...(input.commands !== undefined && input.commands.length > 0 ? { commands: input.commands } : {}),
      };
    case "text":
      return { type: "input_insert_text", text: input.text };
    case "copy":
      return { type: "input_read_clipboard", ...(input.cut === true ? { cut: true } : {}) };
    case "viewport":
      return undefined;
  }
}
