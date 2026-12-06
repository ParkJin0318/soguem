import { z } from "zod";
import { AGENT_KINDS, type AgentKind } from "../../../shared/session/agent-protocol.ts";
import type { EarlierSession } from "../../../shared/session/handoff.ts";
import type { SessionSearchHit } from "../../../shared/session/history.ts";
import { now } from "../../../shared/time.ts";
import type { LocalStore } from "../../core/data/local-store.ts";
import { t } from "../../../shared/i18n.ts";

const liveSessionTabSchema = z.object({
  id: z.string(),
  agent: z.enum(AGENT_KINDS).optional().catch(undefined),
  cwd: z.string().optional(),
  title: z.string().optional(),
  updatedAt: z.string().optional(),
  interruptedAt: z.string().optional(),
  archivedAt: z.string().optional(),
  pinnedAt: z.string().optional(),
  createdAt: z.string().optional(),
  parent: z.string().optional(),
  earlier: z.array(z.object({ sessionID: z.string(), agent: z.enum(AGENT_KINDS), cwd: z.string() })).optional().catch(undefined),
});
export type LiveSessionTabRecord = z.infer<typeof liveSessionTabSchema>;

export interface TabRecordsInit {
  store: LocalStore;
  directoryLabel: (cwd: string) => string;
}

export class TabRecords {
  private readonly dormant = new Map<string, LiveSessionTabRecord>();
  private readonly archived = new Map<string, LiveSessionTabRecord>();
  private readonly saved = new Map<string, string>();
  private readonly pins = new Map<string, string>();
  private readonly created = new Map<string, string>();
  private readonly parents = new Map<string, string>();
  private readonly earlier = new Map<string, readonly EarlierSession[]>();

  constructor(private readonly init: TabRecordsInit) {
    for (const record of init.store.fetchAll("liveSessionTab", liveSessionTabSchema)) {
      if (record.archivedAt !== undefined) this.archived.set(record.id, record);
      else this.dormant.set(record.id, record);
      if (record.pinnedAt !== undefined) this.pins.set(record.id, record.pinnedAt);
      if (record.createdAt !== undefined) this.created.set(record.id, record.createdAt);
      if (record.parent !== undefined) this.parents.set(record.id, record.parent);
      if (record.earlier !== undefined && record.earlier.length > 0) this.earlier.set(record.id, record.earlier);
    }
  }

  dormantRows(): LiveSessionTabRecord[] {
    return [...this.dormant.values()];
  }

  archivedRows(): LiveSessionTabRecord[] {
    return [...this.archived.values()];
  }

  dormantOf(sessionID: string): LiveSessionTabRecord | undefined {
    return this.dormant.get(sessionID);
  }

  isSaved(sessionID: string): boolean {
    return this.saved.has(sessionID);
  }

  pinnedAt(sessionID: string): string | undefined {
    return this.pins.get(sessionID);
  }

  createdAt(sessionID: string): string | undefined {
    return this.created.get(sessionID);
  }

  parentOf(sessionID: string): string | undefined {
    return this.parents.get(sessionID);
  }

  earlierOf(sessionID: string): readonly EarlierSession[] | undefined {
    return this.earlier.get(sessionID);
  }

  hit(record: LiveSessionTabRecord, at: string | undefined): SessionSearchHit {
    return {
      sessionID: record.id, title: record.title ?? t("Session"),
      directoryLabel: record.cwd === undefined ? "" : this.init.directoryLabel(record.cwd),
      modifiedAt: at === undefined ? 0 : Date.parse(at),
      ...(record.cwd !== undefined ? { cwd: record.cwd } : {}),
      ...(record.agent !== undefined ? { agent: record.agent } : {}),
    };
  }

  dormantHits(): SessionSearchHit[] {
    return this.dormantRows().map((record) => this.hit(record, record.updatedAt));
  }

  archivedHits(): SessionSearchHit[] {
    return this.archivedRows().map((record) => this.hit(record, record.archivedAt)).sort((a, b) => b.modifiedAt - a.modifiedAt);
  }

  save(sessionID: string, cwd: string, title: string, agent: AgentKind, parent?: string, earlier?: readonly EarlierSession[]): void {
    this.dormant.delete(sessionID);
    if (parent !== undefined) this.parents.set(sessionID, parent);
    if (earlier !== undefined && earlier.length > 0) this.earlier.set(sessionID, earlier);
    const lineage = (this.earlier.get(sessionID) ?? []).map((each) => each.sessionID).join(",");
    const signature = `${agent}\n${cwd}\n${title}\n${this.parents.get(sessionID) ?? ""}\n${lineage}`;
    if (this.saved.get(sessionID) === signature) return;
    this.saved.set(sessionID, signature);
    if (!this.created.has(sessionID)) this.created.set(sessionID, now());
    this.init.store.upsert("liveSessionTab", { id: sessionID, agent, cwd, title, updatedAt: now(), ...this.meta(sessionID) } satisfies LiveSessionTabRecord);
  }

  markInterrupted(sessionID: string, cwd: string, title: string, agent: AgentKind): void {
    const at = now();
    this.init.store.upsert("liveSessionTab", {
      id: sessionID, agent, cwd, title, updatedAt: at, interruptedAt: at, ...this.meta(sessionID),
    } satisfies LiveSessionTabRecord);
  }

  clearInterrupted(sessionID: string): void {
    const cleared = this.init.store.mutate("liveSessionTab", sessionID, liveSessionTabSchema, (value) => {
      if (value.interruptedAt === undefined) return false;
      delete value.interruptedAt;
      return true;
    });
    if (cleared !== null && this.dormant.has(sessionID)) this.dormant.set(sessionID, cleared);
  }

  reopened(sessionID: string): void {
    this.dormant.delete(sessionID);
    this.archived.delete(sessionID);
  }

  forget(sessionID: string | undefined): void {
    if (sessionID === undefined) return;
    this.dormant.delete(sessionID);
    this.saved.delete(sessionID);
    this.pins.delete(sessionID);
    this.created.delete(sessionID);
    this.parents.delete(sessionID);
    this.earlier.delete(sessionID);
    this.init.store.delete("liveSessionTab", sessionID);
  }

  supersede(fromID: string, toID: string): void {
    if (fromID === toID) return;
    const pinnedAt = this.pins.get(fromID);
    const createdAt = this.created.get(fromID);
    this.forget(fromID);
    if (pinnedAt !== undefined && !this.pins.has(toID)) this.pins.set(toID, pinnedAt);
    if (createdAt !== undefined && !this.created.has(toID)) this.created.set(toID, createdAt);
  }

  pin(sessionID: string, pinned: boolean): void {
    const at = now();
    const updated = this.init.store.mutate("liveSessionTab", sessionID, liveSessionTabSchema, (value) => {
      if (pinned) value.pinnedAt = at;
      else delete value.pinnedAt;
      return true;
    });
    if (updated === null) throw new Error(t("Only sessions with a conversation can be pinned."));
    if (pinned) this.pins.set(sessionID, at);
    else this.pins.delete(sessionID);
    if (this.dormant.has(sessionID)) this.dormant.set(sessionID, updated);
  }

  archive(sessionID: string, live: { cwd?: string; title?: string; agent?: AgentKind } = {}): LiveSessionTabRecord {
    const known = this.dormant.get(sessionID);
    const cwd = live.cwd ?? known?.cwd;
    const title = live.title ?? known?.title;
    const agent = live.agent ?? known?.agent;
    this.pins.delete(sessionID);
    const record: LiveSessionTabRecord = {
      id: sessionID, ...(agent !== undefined ? { agent } : {}), ...(cwd !== undefined ? { cwd } : {}), ...(title !== undefined ? { title } : {}),
      updatedAt: known?.updatedAt ?? now(), archivedAt: now(), ...this.meta(sessionID),
    };
    this.dormant.delete(sessionID);
    this.saved.delete(sessionID);
    this.archived.set(sessionID, record);
    this.init.store.upsert("liveSessionTab", record);
    return record;
  }

  unarchive(sessionID: string): boolean {
    const record = this.archived.get(sessionID);
    if (record === undefined) return false;
    this.archived.delete(sessionID);
    const { archivedAt: _archivedAt, ...rest } = record;
    this.dormant.set(sessionID, rest);
    this.init.store.upsert("liveSessionTab", rest);
    return true;
  }

  private meta(sessionID: string): Pick<LiveSessionTabRecord, "pinnedAt" | "createdAt" | "parent" | "earlier"> {
    const pinnedAt = this.pins.get(sessionID);
    const createdAt = this.created.get(sessionID);
    const parent = this.parents.get(sessionID);
    const earlier = this.earlier.get(sessionID);
    return {
      ...(pinnedAt !== undefined ? { pinnedAt } : {}), ...(createdAt !== undefined ? { createdAt } : {}), ...(parent !== undefined ? { parent } : {}),
      ...(earlier !== undefined ? { earlier: [...earlier] } : {}),
    };
  }
}
