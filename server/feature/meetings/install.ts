import { z } from "zod";
import type { BaseServices } from "../../core/host/services.ts";
import type { AppHost } from "../../core/host/host.ts";
import { MeetingPromptScheduler } from "./app/prompt-scheduler.ts";
import { scheduledPromptWindow } from "./app/meeting-prompt-window.ts";
import type { MeetingServices } from "./meeting-assembly.ts";
import { MEETINGS_LIST_TOPIC, MeetingsModule as MeetingPackageModule } from "./module/meetings-module.ts";
import type { CalendarSeam, KnowledgeSeam, MeetingsSeam } from "../../core/host/seams.ts";
import { meetingKnowledgeSource } from "./knowledge-source.ts";
import { SESSION_ENGINE, type SessionEngine } from "../../core/session/engine.ts";
import { attachPack } from "../../core/session/packs.ts";

export const MEETING_PACK = "soguem-meeting";

export interface MeetingsPart {
  readonly meetings?: MeetingServices;
}

export interface MeetingsModuleOptions {
  now?: () => Date;
}

export class MeetingsModule implements MeetingsSeam {
  readonly name = "meetings";

  private readonly inner: MeetingPackageModule;
  private readonly prompts: MeetingPromptScheduler;

  constructor(private readonly host: AppHost, options: MeetingsModuleOptions = {}) {
    const knowledge = (): KnowledgeSeam | undefined => host.module<KnowledgeSeam>("knowledge");
    this.inner = new MeetingPackageModule({
      publish: (topic, value) => {
        host.publish(topic, value);
        if (topic === MEETINGS_LIST_TOPIC) knowledge()?.changed("meeting");
      },
      emit: (topic, value) => host.emit(topic, value),
      intent: (name, handler) => host.intent(name, z.unknown(), handler),
      cli: (name, handler) => host.cli(name, z.unknown(), handler),
      reload: () => host.reload(),
      notices: () => host.services?.meetingNotices ?? [],
      rank: async (query, limit, rerank) => {
        const found = await knowledge()?.search({ query, sources: ["meeting"], k: limit, ...(rerank === false ? { rerank: false } : {}) });
        return found?.hits.map((hit) => ({ id: hit.id.slice("meeting:".length), snippet: hit.snippet }));
      },
    });
    knowledge()?.register(meetingKnowledgeSource(() => this.inner.allMeetings()));
    this.prompts = new MeetingPromptScheduler({
      schedule: () => host.module<CalendarSeam>("calendar")?.calendarSchedule(),
      window: () => scheduledPromptWindow(host.settings),
      refresh: () => host.module<CalendarSeam>("calendar")?.loadCalendar(),
      offer: (meeting) => this.inner.offerScheduled(meeting),
      ...(options.now === undefined ? {} : { now: options.now }),
    });
    host.blockReassembly(() => this.isRecording());
  }

  isRecording(): boolean {
    return this.inner.isRecording();
  }

  isProcessing(): boolean {
    return this.inner.isProcessing();
  }

  settled(): Promise<void> {
    return this.inner.settled();
  }

  assembled(services: BaseServices & MeetingsPart): void {
    if (services.meetings !== undefined) this.inner.install(services.meetings);
    attachPack(this.host.module<SessionEngine>(SESSION_ENGINE), this.name, services.packsRoot, MEETING_PACK);
  }

  async bootstrapped(): Promise<void> {
    await this.inner.bootstrapped();
    this.prompts.start();
  }

  async reload(): Promise<void> {
    await this.inner.reload();
    this.prompts.inputsMayHaveChanged();
  }

  clientQuitting(): Promise<void> {
    return this.inner.clientQuitting();
  }

  shutdown(): void {
    this.host.module<SessionEngine>(SESSION_ENGINE)?.unextend(this.name);
    this.prompts.stop();
    this.inner.shutdown();
  }
}

export function install(host: AppHost, options: MeetingsModuleOptions = {}): MeetingsModule {
  return new MeetingsModule(host, options);
}
