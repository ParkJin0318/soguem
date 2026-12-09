import { realpathSync } from "node:fs";
import { basename, resolve, sep } from "node:path";
import {
  DESKTOP_STATUS_TOPIC, desktopOpenTopic, desktopSessionTopic,
  type DesktopActivityView, type DesktopAppChoice, type DesktopAppView, type DesktopSessionValue, type DesktopStatusValue,
} from "../../../shared/protocol/desktop.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { toISO } from "../../../shared/time.ts";
import { t } from "../../../shared/i18n.ts";
import { DesktopUnavailable, desktopArgs, type DesktopEnvelope, type DesktopError, type DesktopRunning } from "./cli.ts";
import { permissionHolder } from "./permissions.ts";

export interface DesktopCenterInit {
  cli: DesktopRunning;
  publish(topic: string, value: unknown): void;
  emit(topic: string, value: unknown): void;
  executableOf(pid: number): Promise<string | undefined>;
  alive(pid: number): boolean;
  now?: () => Date;
}

export interface AttachedApp {
  key: string;
  name: string;
  pids: number[];
  development: boolean;
  running: boolean;
}

export interface AttachOutcome {
  app: AttachedApp;
  launched: boolean;
  windows: { id: string; title: string }[];
}

interface SnapshotNote {
  app: string;
  labels: Map<string, string>;
}

interface SessionState {
  roots: string[];
  apps: Map<string, AttachedApp>;
  opening?: Promise<string>;
  snapshots: Map<string, SnapshotNote>;
  activity: DesktopActivityView[];
  cursor: boolean;
  seen: boolean;
}

interface ProcessEntry {
  name: string;
  pid: number;
  bundleID?: string;
  presentation?: string;
}

const LAUNCH_TIMEOUT_MS = 30_000;
const SNAPSHOT_LIMIT = 64;
const LABEL_LIMIT = 4000;
const ACTIVITY_LIMIT = 30;
const REF = /^@([A-Za-z0-9]+):e\d+$/;

const roleNames = (): Readonly<Record<string, string>> => ({
  button: t("Button"), textfield: t("Text field"), textarea: t("Text field"), checkbox: t("Checkbox"),
  radiobutton: t("Radio button"), link: t("Link"), menuitem: t("Menu item"), menubutton: t("Menu button"),
  popupbutton: t("Pop-up button"), combobox: t("Combo box"), tab: t("Tab"), slider: t("Slider"),
  switch: t("Switch"), treeitem: t("Item"), row: t("Row"), cell: t("Cell"), listitem: t("Item"),
  scrollarea: t("Scroll area"), statictext: t("Text"), image: t("Image"), window: t("Window"),
});

function elementLabel(role: unknown, name: unknown): string {
  const kind = typeof role === "string" && role !== "" ? roleNames()[role] ?? role : t("Element");
  const text = typeof name === "string" ? name.replace(/\s+/g, " ").trim() : "";
  const shown = text.length > 40 ? `${text.slice(0, 40)}…` : text;
  return text === "" ? kind : t("{kind} \"{shown}\"", { kind, shown });
}

function real(path: string): string {
  try {
    return realpathSync(path);
  } catch {
    return resolve(path);
  }
}

export function isUnderRoots(executable: string, roots: readonly string[]): boolean {
  const path = real(executable);
  return roots.some((root) => {
    const base = real(root);
    return base !== sep && path.startsWith(base.endsWith(sep) ? base : `${base}${sep}`);
  });
}

function record(value: unknown): Record<string, unknown> | undefined {
  return typeof value === "object" && value !== null && !Array.isArray(value) ? value as Record<string, unknown> : undefined;
}

export class DesktopCenter {
  private readonly states = new Map<string, SessionState>();
  private lastStatus: DesktopStatusValue | undefined;
  private activitySeq = 0;

  constructor(private readonly init: DesktopCenterInit) {}

  async refreshStatus(): Promise<DesktopStatusValue> {
    const value = await this.readStatus();
    this.lastStatus = value;
    this.init.publish(DESKTOP_STATUS_TOPIC, value);
    return value;
  }

  private async readStatus(): Promise<DesktopStatusValue> {
    let envelope: DesktopEnvelope;
    try {
      envelope = await this.init.cli.run(["status"], { timeout: 10 });
    } catch (error) {
      return error instanceof DesktopUnavailable
        ? { state: "missing", title: t("agent-desktop is missing"), detail: t("Install it from the setup status in Settings.") }
        : { state: "failed", title: t("agent-desktop isn't responding"), detail: errorMessage(error) };
    }
    if (!envelope.ok) return { state: "failed", title: t("agent-desktop isn't responding"), detail: envelope.error.message };
    const data = record(envelope.data);
    const version = typeof data?.version === "string" ? { version: data.version } : {};
    const access = record(record(data?.permissions)?.accessibility)?.state;
    return access === "granted"
      ? { state: "ready", ...version }
      : {
        state: "denied", title: t("No Accessibility permission"),
        detail: t("Turn on {app} under Accessibility from the setup status in Settings.", { app: permissionHolder() }), ...version,
      };
  }

  track(sessionID: string, roots: readonly string[]): void {
    this.state(sessionID).roots = roots.filter((root) => root !== "");
  }

  private state(sessionID: string): SessionState {
    let state = this.states.get(sessionID);
    if (state === undefined) {
      state = { roots: [], apps: new Map(), snapshots: new Map(), activity: [], cursor: true, seen: false };
      this.states.set(sessionID, state);
    }
    return state;
  }

  session(sessionID: string): DesktopSessionValue {
    const state = this.states.get(sessionID);
    if (state === undefined) return { apps: [], activity: [], cursor: true };
    return { apps: [...state.apps.values()].map((app) => this.view(app)), activity: state.activity, cursor: state.cursor };
  }

  private view(app: AttachedApp): DesktopAppView {
    const detail = !app.running ? t("Not running") : app.development ? t("Development build") : undefined;
    return {
      key: app.key, name: app.name, running: app.running,
      ...(detail !== undefined ? { detail } : {}),
      policy: app.development
        ? t("Actions follow the session's permission mode.")
        : t("Asks before every action."),
    };
  }

  private publish(sessionID: string): void {
    this.init.publish(desktopSessionTopic(sessionID), this.session(sessionID));
  }

  attached(sessionID: string, query: string): AttachedApp | undefined {
    return this.states.get(sessionID)?.apps.get(query.trim().toLowerCase());
  }

  scope(sessionID: string, app?: string): AttachedApp {
    const apps = [...(this.states.get(sessionID)?.apps.values() ?? [])];
    if (apps.length === 0) throw new Error("이 세션에 붙인 앱이 없습니다. 먼저 desktop_attach 로 앱을 붙이십시오.");
    const names = apps.map((candidate) => candidate.name).join(", ");
    if (app === undefined || app.trim() === "") {
      if (apps.length === 1) return apps[0]!;
      throw new Error(`붙인 앱이 여럿입니다(${names}). app 에 하나를 적으십시오.`);
    }
    const found = this.attached(sessionID, app);
    if (found === undefined) throw new Error(`「${app}」 는 이 세션에 붙인 앱이 아닙니다(붙인 앱: ${names}). desktop_attach 로 먼저 붙이십시오.`);
    return found;
  }

  refOwner(sessionID: string, ref: string): AttachedApp {
    const state = this.states.get(sessionID);
    const snapshot = REF.exec(ref)?.[1];
    const note = snapshot === undefined ? undefined : state?.snapshots.get(snapshot);
    const app = note === undefined ? undefined : state?.apps.get(note.app);
    if (app === undefined) {
      throw new Error(`${ref} 는 이 세션이 붙인 앱에서 찍은 snapshot 의 ref 가 아닙니다. desktop_snapshot 을 다시 찍어 그 ref 를 쓰십시오.`);
    }
    return app;
  }

  refLabel(sessionID: string, ref: string): string | undefined {
    const snapshot = REF.exec(ref)?.[1];
    return snapshot === undefined ? undefined : this.states.get(sessionID)?.snapshots.get(snapshot)?.labels.get(ref);
  }

  async choices(sessionID: string): Promise<DesktopAppChoice[]> {
    const entries = await this.processes();
    const state = this.states.get(sessionID);
    if (state !== undefined && await this.reconcile(state, entries)) this.publish(sessionID);
    const names = new Map<string, string>();
    for (const entry of entries) if (entry.presentation === "foreground") names.set(entry.name.toLowerCase(), entry.name);
    return [...names.entries()]
      .sort(([, left], [, right]) => left.localeCompare(right, undefined, { numeric: true }))
      .map(([key, name]) => ({ name, attached: state?.apps.has(key) === true }));
  }

  async attach(sessionID: string, query: string, options: { activate?: boolean; announce?: boolean } = {}): Promise<AttachOutcome> {
    const wanted = query.trim();
    if (wanted === "") throw new Error(t("Enter the name of the app to attach."));
    const state = this.state(sessionID);
    const known = state.apps.get(wanted.toLowerCase());
    let matches = await this.matching(known?.name ?? wanted);
    const launched = matches.length === 0;
    if (launched || options.activate === true) {
      const envelope = await this.init.cli.run(
        desktopArgs(["launch"], { activate: options.activate === true, timeout: LAUNCH_TIMEOUT_MS }, [known?.name ?? wanted]),
        { timeout: LAUNCH_TIMEOUT_MS / 1000 + 15 },
      );
      if (!envelope.ok) throw new Error(t("Couldn't launch {wanted}: {message}", { wanted, message: envelope.error.message }));
      const data = record(envelope.data);
      const name = typeof data?.app === "string" ? data.app : wanted;
      matches = await this.matching(name);
      if (matches.length === 0 && typeof data?.pid === "number") matches = [{ name, pid: data.pid }];
    }
    const first = matches[0];
    if (first === undefined) throw new Error(`「${wanted}」 앱을 찾지 못했습니다. desktop_list_apps 가 적는 이름이나 번들 ID 를 주십시오.`);
    const app: AttachedApp = { key: first.name.toLowerCase(), name: first.name, pids: [], development: false, running: true };
    await this.identify(state, app, matches);
    const fresh = !state.apps.has(app.key);
    state.apps.set(app.key, app);
    if (fresh) this.log(sessionID, { label: launched ? t("Launched and attached app") : t("Attached app"), app: app.name });
    else this.publish(sessionID);
    if (fresh && options.announce === true) this.init.emit(desktopOpenTopic(sessionID), null);
    await this.sessionID(sessionID).catch(() => undefined);
    return { app, launched, windows: await this.windows(sessionID, app).catch(() => []) };
  }

  detach(sessionID: string, key?: string): AttachedApp[] {
    const state = this.states.get(sessionID);
    if (state === undefined) return [];
    const removed = key === undefined ? [...state.apps.values()] : [state.apps.get(key.trim().toLowerCase())].filter((app) => app !== undefined);
    for (const app of removed) {
      state.apps.delete(app.key);
      for (const [id, note] of state.snapshots) if (note.app === app.key) state.snapshots.delete(id);
      this.log(sessionID, { label: t("Detached app"), app: app.name });
    }
    return removed;
  }

  async windows(sessionID: string, app: AttachedApp): Promise<{ id: string; title: string }[]> {
    const envelope = await this.run(sessionID, desktopArgs(["list-windows"], { app: app.name }));
    if (!envelope.ok || !Array.isArray(envelope.data)) return [];
    return envelope.data.flatMap((window) => {
      const entry = record(window);
      return typeof entry?.id === "string" ? [{ id: entry.id, title: typeof entry.title === "string" ? entry.title : "" }] : [];
    });
  }

  private async processes(): Promise<ProcessEntry[]> {
    const envelope = await this.init.cli.run(["list-apps"], { timeout: 20 });
    if (!envelope.ok) throw new Error(t("Couldn't read the running apps: {message}", { message: envelope.error.message }));
    const apps = record(envelope.data)?.apps;
    if (!Array.isArray(apps)) return [];
    return apps.flatMap((value) => {
      const entry = record(value);
      if (typeof entry?.name !== "string" || typeof entry.pid !== "number") return [];
      return [{
        name: entry.name, pid: entry.pid,
        ...(typeof entry.bundle_id === "string" ? { bundleID: entry.bundle_id } : {}),
        ...(typeof entry.presentation === "string" ? { presentation: entry.presentation } : {}),
      }];
    });
  }

  private async matching(query: string, entries?: ProcessEntry[]): Promise<ProcessEntry[]> {
    const all = entries ?? await this.processes();
    const lowered = query.toLowerCase();
    const bundleName = lowered.endsWith(".app") || lowered.endsWith(".app/") ? basename(lowered.replace(/\/$/, ""), ".app") : undefined;
    const hit = all.find((entry) => entry.name.toLowerCase() === lowered)
      ?? all.find((entry) => entry.bundleID?.toLowerCase() === lowered)
      ?? (bundleName === undefined ? undefined : all.find((entry) => entry.name.toLowerCase() === bundleName));
    return hit === undefined ? [] : all.filter((entry) => entry.name === hit.name);
  }

  private async identify(state: SessionState, app: AttachedApp, matches: readonly ProcessEntry[]): Promise<void> {
    const paths = await Promise.all(matches.map((entry) => this.init.executableOf(entry.pid).catch(() => undefined)));
    app.pids = matches.map((entry) => entry.pid);
    app.running = matches.length > 0;
    app.development = paths.length > 0 && state.roots.length > 0
      && paths.every((path) => path !== undefined && isUnderRoots(path, state.roots));
  }

  private async reconcile(state: SessionState, entries?: ProcessEntry[]): Promise<boolean> {
    const stale = [...state.apps.values()].filter((app) => !app.running || app.pids.length === 0 || !app.pids.every((pid) => this.init.alive(pid)));
    if (stale.length === 0) return false;
    const all = entries ?? await this.processes();
    let changed = false;
    for (const app of stale) {
      const before = `${app.running}:${app.development}:${app.pids.join(",")}`;
      await this.identify(state, app, await this.matching(app.name, all));
      if (!app.running) app.development = false;
      changed ||= before !== `${app.running}:${app.development}:${app.pids.join(",")}`;
    }
    return changed;
  }

  trusted(app: AttachedApp): boolean {
    return app.development && app.pids.length > 0 && app.pids.every((pid) => this.init.alive(pid));
  }

  private sessionID(sessionID: string): Promise<string> {
    const state = this.state(sessionID);
    state.opening ??= this.open(sessionID, state).catch((error: unknown) => {
      state.opening = undefined;
      throw error;
    });
    return state.opening;
  }

  private async open(sessionID: string, state: SessionState): Promise<string> {
    const envelope = await this.init.cli.run(
      desktopArgs(["session", "start"], { name: `soguem-${sessionID.slice(0, 8)}`, no_trace: true, cursor: state.cursor }),
      { timeout: 20 },
    );
    const id = envelope.ok ? record(envelope.data)?.session_id : undefined;
    if (typeof id !== "string") {
      const reason = envelope.ok ? t("There's no session id.") : envelope.error.message;
      throw new Error(t("Couldn't open an agent-desktop session: {reason}", { reason }));
    }
    return id;
  }

  plain(args: readonly string[], options: { timeout?: number } = {}): Promise<DesktopEnvelope> {
    return this.init.cli.run(args, options);
  }

  async run(sessionID: string, args: readonly string[], options: { timeout?: number } = {}): Promise<DesktopEnvelope> {
    const state = this.state(sessionID);
    if (await this.reconcile(state).catch(() => false)) this.publish(sessionID);
    let envelope = await this.init.cli.run(["--session", await this.sessionID(sessionID), ...args], options);
    if (!envelope.ok && record(envelope.error.details)?.kind === "session_ended") {
      state.opening = undefined;
      state.snapshots.clear();
      envelope = await this.init.cli.run(["--session", await this.sessionID(sessionID), ...args], options);
    }
    return envelope;
  }

  remember(sessionID: string, app: AttachedApp, envelope: DesktopEnvelope): void {
    if (!envelope.ok) return;
    const data = record(envelope.data);
    const snapshot = data?.snapshot_id;
    if (typeof snapshot !== "string") return;
    const state = this.state(sessionID);
    let note = state.snapshots.get(snapshot);
    if (note === undefined) {
      note = { app: app.key, labels: new Map() };
      state.snapshots.set(snapshot, note);
      for (const id of state.snapshots.keys()) {
        if (state.snapshots.size <= SNAPSHOT_LIMIT) break;
        state.snapshots.delete(id);
      }
    }
    const labels = note.labels;
    const add = (ref: unknown, role: unknown, name: unknown): void => {
      if (typeof ref === "string" && (labels.size < LABEL_LIMIT || labels.has(ref))) labels.set(ref, elementLabel(role, name));
    };
    const walk = (node: unknown): void => {
      const entry = record(node);
      if (entry === undefined) return;
      add(entry.ref_id, entry.role, entry.name);
      if (Array.isArray(entry.children)) for (const child of entry.children) walk(child);
    };
    walk(data?.tree);
    if (Array.isArray(data?.matches)) for (const match of data.matches) walk(match);
    add(data?.ref, data?.role, data?.text);
  }

  noteAction(sessionID: string, entry: { label: string; app?: string }, outcome: DesktopEnvelope | { failure: string }): void {
    const failure = "failure" in outcome ? outcome.failure : outcome.ok ? undefined : describeFailure(outcome.error);
    this.log(sessionID, { ...entry, ...(failure !== undefined ? { failure } : {}) });
  }

  private log(sessionID: string, entry: { label: string; app?: string; failure?: string }): void {
    const state = this.state(sessionID);
    this.activitySeq += 1;
    state.activity = [{
      id: String(this.activitySeq), at: toISO(this.init.now?.() ?? new Date()), label: entry.label,
      ...(entry.app !== undefined ? { app: entry.app } : {}),
      tone: entry.failure === undefined ? "neutral" as const : "error" as const,
      ...(entry.failure !== undefined ? { detail: entry.failure } : {}),
    }, ...state.activity].slice(0, ACTIVITY_LIMIT);
    this.publish(sessionID);
  }

  async setCursor(sessionID: string, on: boolean): Promise<void> {
    const state = this.state(sessionID);
    if (state.cursor === on) return;
    state.cursor = on;
    this.publish(sessionID);
    if (state.opening === undefined) return;
    const envelope = await this.init.cli.run(["--session", await state.opening, "cursor-overlay", on ? "enable" : "disable"], { timeout: 20 });
    if (!envelope.ok) throw new Error(t("Couldn't change the cursor display: {message}", { message: envelope.error.message }));
  }

  retain(ids: ReadonlySet<string>): void {
    for (const [sessionID, state] of this.states) {
      if (ids.has(sessionID)) state.seen = true;
      else if (state.seen) {
        this.states.delete(sessionID);
        void this.end(state);
      }
    }
  }

  async close(): Promise<void> {
    const states = [...this.states.values()];
    this.states.clear();
    await Promise.all(states.map((state) => this.end(state)));
  }

  async sweep(): Promise<void> {
    const listed = await this.init.cli.run(["session", "list"], { timeout: 20 });
    const sessions = listed.ok ? record(listed.data)?.sessions : undefined;
    const open = new Set<string>();
    for (const state of this.states.values()) if (state.opening !== undefined) open.add(await state.opening.catch(() => ""));
    if (Array.isArray(sessions)) {
      for (const value of sessions) {
        const entry = record(value);
        const id = entry?.session_id;
        if (typeof id !== "string" || open.has(id) || entry?.ended_at !== null) continue;
        await this.init.cli.run(["session", "end", "--", id], { timeout: 20 }).catch(() => undefined);
      }
    }
    await this.init.cli.run(["session", "gc", "--ended"], { timeout: 30 }).catch(() => undefined);
  }

  private async end(state: SessionState): Promise<void> {
    if (state.opening === undefined) return;
    try {
      const id = await state.opening;
      await this.init.cli.run(["session", "end", "--", id], { timeout: 20 });
      await this.init.cli.run(["session", "gc", "--ended"], { timeout: 30 });
    } catch {
    }
  }
}

export function describeFailure(error: DesktopError): string {
  return `${error.code}: ${error.message}`;
}
