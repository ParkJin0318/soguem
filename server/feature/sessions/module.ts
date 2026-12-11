import { z } from "zod";
import type { BaseServices } from "../../core/host/services.ts";
import type { AppHost } from "../../core/host/host.ts";
import type { KnowledgeSeam, SessionPlaceInput, SessionsSeam } from "../../core/host/seams.ts";
import { SESSIONS_LIST_TOPIC, SESSIONS_REGISTRY_TOPIC } from "../../../shared/protocol/sessions.ts";
import { AGENT_KINDS, LEGACY_AGENT_KIND } from "../../../shared/session/agent-protocol.ts";
import { SESSION_GROUPINGS, SESSION_SORTS, SESSION_STATUS_FILTERS } from "../../../shared/session/session-list.ts";
import type { LiveExtras, SessionEngine } from "../../core/session/engine.ts";
import { packDirectory } from "../../core/session/packs.ts";
import { ExternalSessionRegistry, liveExternalRegistrySeams } from "./external-registry.ts";
import { sessionKnowledgeSource } from "./knowledge-source.ts";
import { SessionListSource } from "./list-source.ts";
import { peerSessions } from "./peers.ts";
import { SpawnedTasks } from "./spawn-tasks.ts";
import { SessionWorkers } from "./workers.ts";
import { TabRecords } from "./tab-records.ts";
import { TabWorktrees } from "./tab-worktrees.ts";
import { SessionTabs } from "./tabs.ts";
import { SessionWorktrees } from "./worktrees.ts";
import { t } from "../../../shared/i18n.ts";

export const SESSIONS_PACK = "soguem-sessions";

export interface SessionsModuleOptions {
  worktreesRoot?: string;
  prewarm?: boolean | { delayMs: number };
}

export class SessionsModule implements SessionsSeam {
  readonly name = "sessions";

  private readonly records: TabRecords;
  private readonly worktrees: TabWorktrees;
  private readonly list: SessionListSource;
  private readonly tabs: SessionTabs;
  private readonly spawned: SpawnedTasks;
  private readonly workers: SessionWorkers;
  private readonly registry: ExternalSessionRegistry;

  constructor(private readonly host: AppHost, private readonly engine: SessionEngine, options: SessionsModuleOptions = {}) {
    const worktrees = new SessionWorktrees({
      store: host.store,
      ...(options.worktreesRoot !== undefined ? { root: options.worktreesRoot } : {}),
    });
    this.records = new TabRecords({ store: host.store, directoryLabel: (cwd) => worktrees.targetAt(cwd).label });
    this.worktrees = new TabWorktrees({
      all: worktrees, records: this.records,
      tabs: () => this.tabs.sessions,
      notice: (text) => { void host.notifier.notice(text); },
      removed: () => {
        this.list.forgetFacts();
        this.publishLive();
      },
    });
    this.registry = new ExternalSessionRegistry(
      liveExternalRegistrySeams(engine.home),
      () => {
        const livePIDs = new Set<number>();
        const liveSessionIDs = new Set<string>();
        for (const session of engine.allSessions()) {
          if (session.pid !== undefined) livePIDs.add(session.pid);
          if (session.sessionID !== undefined) liveSessionIDs.add(session.sessionID);
        }
        return { livePIDs, liveSessionIDs };
      },
      () => {
        host.publish(SESSIONS_REGISTRY_TOPIC, this.registry.state());
        host.publish(SESSIONS_LIST_TOPIC, this.list.state());
      },
    );
    this.list = new SessionListSource({
      store: host.store, engine, records: this.records, worktrees,
      elsewhere: () => this.registry.externalRows(),
      standingRecord: (liveID) => this.tabs.standingRecord(liveID),
    });
    this.workers = new SessionWorkers({
      engine, clients: host.clients,
      open: (input) => this.tabs.openWorker(input),
      limit: () => host.settings.sessionWorkerLimit,
      publish: () => this.publishLive(),
    });
    this.spawned = new SpawnedTasks(peerSessions(engine, host.clients, this.workers), this.workers);
    this.tabs = new SessionTabs({
      host, engine, records: this.records, worktrees: this.worktrees, spawned: this.spawned, workers: this.workers,
      publish: () => this.publishLive(),
      ...(options.prewarm === undefined || options.prewarm === false ? {} : { prewarm: options.prewarm === true ? { delayMs: 1_500 } : options.prewarm }),
    });

    engine.attach({
      sessions: () => this.tabs.sessions,
      request: (session, request) => this.tabs.handleRequest(request, session),
      close: (session, closing) => this.tabs.close(session.id, closing),
      closeConfirmation: (session) => this.tabs.closeConfirmation(session),
      beforeShutdown: () => {
        this.tabs.markInterrupted();
        return this.tabs.handOverSpare();
      },
      interruptedTurns: () => this.tabs.interruptedTurns(),
      outstanding: (session) => this.workers.outstanding(session),
    });
    engine.decorateLive(() => this.liveExtras());
    engine.extend(this.spawned.extension());
    this.registerIntents();
    host.module<KnowledgeSeam>("knowledge")?.register(sessionKnowledgeSource({
      stores: () => engine.agents.all().flatMap((definition) => {
        const records = definition.history?.records?.({ home: engine.home });
        return records === undefined ? [] : [{ agent: definition.kind, records }];
      }),
    }));
  }

  assembled(services: BaseServices): void {
    this.spawned.packDirectory = packDirectory(services.packsRoot, SESSIONS_PACK);
    this.tabs.refreshPlaces();
    this.publishLive();
    this.worktrees.sweepOnce();
  }

  reload(): void {
    this.tabs.refreshPlaces();
    this.publishLive();
  }

  shutdown(): void {
    this.registry.stop();
  }

  publishLive(): void {
    this.engine.publishLive();
  }

  private liveExtras(): LiveExtras {
    this.tabs.saveRecords();
    this.host.publish(SESSIONS_LIST_TOPIC, this.list.state());
    const focused = this.tabs.focused;
    const places = this.tabs.places;
    return {
      ...(focused !== undefined ? { focusedSessionID: focused } : {}),
      launchTargets: places.targets,
      launchTargetsTitle: places.title,
      dormant: this.records.dormantHits(),
      archived: this.records.archivedHits(),
    };
  }

  worktreeOpenIn(path: string): string | undefined {
    return this.worktrees.openIn(path);
  }

  async openPlace(input: SessionPlaceInput): Promise<{ id: string }> {
    return { id: (await this.tabs.openPlace(input)).id };
  }

  closePlace(directory: string): Promise<void> {
    return this.tabs.closePlace(directory);
  }

  reservePlaces(root: string): void {
    this.list.reserve(root);
    this.tabs.reserve(root);
    this.publishLive();
  }

  private archiveGroup(groupKey: string): number {
    const group = this.list.state().groups.find((candidate) => candidate.key === groupKey);
    if (group === undefined) throw new Error(t("Couldn't find the group. The list may have changed."));
    let archived = 0;
    for (const row of group.rows) {
      if (!row.actions.includes("archive")) continue;
      if (row.target.kind === "live") this.tabs.archive({ id: row.target.id });
      else if (row.target.kind === "past") this.tabs.archive({ sessionID: row.target.hit.sessionID });
      else continue;
      archived += 1;
    }
    return archived;
  }

  private registerIntents(): void {
    const host = this.host;

    host.intent("sessions.open", z.object({ directory: z.string(), worktree: z.boolean().optional() }),
      async ({ directory, worktree }) => ({ id: (await this.tabs.openIn(directory, worktree === true)).id }));
    host.intent("sessions.continue", z.object({ directory: z.string() }),
      async ({ directory }) => ({ id: (await this.tabs.continueIn(directory)).id }));
    host.intent("sessions.search", z.object({ query: z.string(), directory: z.string().optional() }), ({ query, directory }) => this.engine.searchSessions(query, directory));
    host.intent("sessions.resumePast", z.object({
      sessionID: z.string(), cwd: z.string(), title: z.string().optional(), agent: z.enum(AGENT_KINDS).optional(),
    }), async (args) => ({ id: (await this.tabs.resumePast(args.sessionID, args.cwd, args.title, undefined, args.agent)).id }));
    host.intent("sessions.transcript", z.object({
      sessionID: z.string(), cwd: z.string(), agent: z.enum(AGENT_KINDS).optional(),
    }), ({ sessionID, cwd, agent }) => {
      const record = this.records.dormantOf(sessionID);
      const earlier = this.records.earlierOf(sessionID);
      return this.engine.readTranscript({
        sessionID, cwd, agent: agent ?? record?.agent ?? LEGACY_AGENT_KIND, ...(record?.title !== undefined ? { title: record.title } : {}),
        ...(earlier !== undefined ? { earlier } : {}),
      });
    });
    host.intent("sessions.spawnTask", z.object({
      taskID: z.string(), title: z.string(), prompt: z.string(), cwd: z.string().optional(),
    }), async (args) => ({ id: (await this.tabs.openSpawned(args)).id }));

    host.intent("sessions.archive", z.object({
      id: z.string().optional(), sessionID: z.string().optional(), discardWorktree: z.boolean().optional(),
    }), (input) => this.tabs.requestArchive(input));
    host.intent("sessions.archiveGroup", z.object({ groupKey: z.string() }), ({ groupKey }) => ({ archived: this.archiveGroup(groupKey) }));
    host.intent("sessions.unarchive", z.object({ sessionID: z.string() }), ({ sessionID }) => {
      if (this.records.unarchive(sessionID)) this.publishLive();
      return null;
    });
    host.intent("sessions.dormant.dismiss", z.object({ sessionID: z.string(), discardWorktree: z.boolean().optional() }), ({ sessionID, discardWorktree }) =>
      this.tabs.dismissDormant(sessionID, discardWorktree === true));
    host.intent("sessions.markUnread", z.object({ id: z.string() }), ({ id }) => {
      this.engine.need(id);
      this.engine.attention.markUnread(id);
      return null;
    });
    host.intent("sessions.pin", z.object({ sessionID: z.string(), pinned: z.boolean() }), ({ sessionID, pinned }) => {
      this.records.pin(sessionID, pinned);
      this.publishLive();
      return null;
    });
    host.intent("sessions.list.view", z.object({
      view: z.object({
        groupBy: z.enum(SESSION_GROUPINGS).optional(), sortBy: z.enum(SESSION_SORTS).optional(), status: z.enum(SESSION_STATUS_FILTERS).optional(),
      }).optional(),
      reset: z.boolean().optional(),
    }), (input) => {
      this.list.setView({
        ...(input.reset !== undefined ? { reset: input.reset } : {}),
        ...(input.view !== undefined ? {
          view: {
            ...(input.view.groupBy !== undefined ? { groupBy: input.view.groupBy } : {}),
            ...(input.view.sortBy !== undefined ? { sortBy: input.view.sortBy } : {}),
            ...(input.view.status !== undefined ? { status: input.view.status } : {}),
          },
        } : {}),
      });
      this.publishLive();
      return null;
    });

    host.intent("sessions.worktrees", z.unknown(), () => this.worktrees.list());
    host.intent("sessions.worktree.remove", z.object({ path: z.string(), discard: z.boolean().optional() }), ({ path, discard }) =>
      this.worktrees.remove(path, discard === true));
    host.intent("sessions.worktrees.cleanup", z.object({ includeDirty: z.boolean() }), ({ includeDirty }) => this.worktrees.cleanup(includeDirty));

    host.intent("sessions.registry.watch", z.object({ viewer: z.enum(["session", "phone"]), on: z.boolean() }), ({ viewer, on }) => {
      this.registry.watch(viewer, on);
      return null;
    });
    host.intent("sessions.registry.handoff", z.object({ key: z.string() }), async ({ key }) => ({
      id: await this.registry.handoff(key, async (row) => (await this.tabs.resumePast(row.sessionID, row.cwd, row.displayName, undefined, row.agent)).id),
    }));
    host.intent("sessions.registry.close", z.object({ key: z.string() }), async ({ key }) => {
      await this.registry.close(key);
      return null;
    });
    host.intent("sessions.registry.dismissError", z.unknown(), () => {
      this.registry.dismissError();
      return null;
    });
  }
}

export function install(host: AppHost, engine: SessionEngine, options: SessionsModuleOptions = {}): SessionsModule {
  return new SessionsModule(host, engine, options);
}
