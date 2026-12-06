import { existsSync } from "node:fs";
import { z } from "zod";
import { integrationSettingsSchema } from "../../../shared/models/integration-settings.ts";
import {
  ONBOARDING_CHAT_STREAM_EVENT, ONBOARDING_CHAT_TOPIC, ONBOARDING_DRAFT_TOPIC, ONBOARDING_INTENTS,
} from "../../../shared/protocol/onboarding.ts";
import type { AppHost, AppModule } from "../../core/host/host.ts";
import { SessionShellContext, resolveExecutable } from "../../core/session/shell-environment.ts";
import { expandTilde } from "../../core/data/home-path.ts";
import { checkSettings } from "../settings-check.ts";
import { SettingsSuggester } from "../settings-suggest.ts";
import { OnboardingChat, type OnboardingLaunch, type OnboardingLaunchProblem, type ConnectionFactory } from "./chat.ts";
import { agentExecutableSetting, serverAgents } from "../../core/engine/agents.ts";
import type { AgentKind } from "../../../shared/session/agent-protocol.ts";
import { OnboardingDraft, type DraftSuggestions } from "./draft.ts";
import { scanMachine } from "./scan.ts";
import { isLocale, t } from "../../../shared/i18n.ts";

export const ONBOARDING_MODULE = "onboarding";

export interface OnboardingModuleOptions {
  suggestions?: DraftSuggestions;
  check?: typeof checkSettings;
  launch?: (agent: AgentKind) => Promise<OnboardingLaunch | OnboardingLaunchProblem>;
  connection?: ConnectionFactory;
}

const patchSchema = z.object({ patch: z.record(z.string(), z.unknown()) });

export function install(host: AppHost, options: OnboardingModuleOptions = {}): AppModule {
  const suggestions = options.suggestions ?? new SettingsSuggester();
  const check = options.check ?? checkSettings;
  const shell = new SessionShellContext();
  let draft: OnboardingDraft | undefined;
  let chat: OnboardingChat | undefined;

  const labels = new Map(serverAgents().all().map((definition) => [definition.kind, definition.label]));
  const launch = options.launch ?? (async (agent: AgentKind): Promise<OnboardingLaunch | OnboardingLaunchProblem> => {
    const environment = await shell.environment();
    const written = (draft === undefined ? "" : agentExecutableSetting(draft.draft, agent)) || agent;
    const executable = written.startsWith("/") || written.startsWith("~")
      ? (existsSync(expandTilde(written)) ? expandTilde(written) : undefined)
      : resolveExecutable(written, environment.PATH);
    if (executable === undefined) {
      const name = labels.get(agent) ?? agent;
      return {
        problem: t("Couldn't find {name}. Install it and sign in to set up soguem in a conversation.", { name }),
        missing: true,
      };
    }
    return { executable, environment };
  });

  const ready = (): { draft: OnboardingDraft; chat: OnboardingChat } => {
    if (draft === undefined || chat === undefined) throw new Error(t("Onboarding isn't ready yet."));
    return { draft, chat };
  };

  let opening: Promise<void> | undefined;
  let openRequested = false;
  const begin = (): void => {
    if (!openRequested || opening !== undefined || draft === undefined || chat === undefined) return;
    const current = draft;
    const talk = chat;
    opening = current.start().finally(() => talk.checkAvailability());
  };
  host.intent(ONBOARDING_INTENTS.open, z.object({}).passthrough(), () => {
    openRequested = true;
    begin();
  });
  host.intent(ONBOARDING_INTENTS.patch, patchSchema, ({ patch }) => {
    const { id: _id, ...rest } = patch;
    ready().draft.patch(rest as Parameters<OnboardingDraft["patch"]>[0]);
    if (isLocale(rest.locale)) host.previewLocale(rest.locale);
  });
  host.intent(ONBOARDING_INTENTS.chatStart, z.object({}).passthrough(), () => ready().chat.start());
  host.intent(ONBOARDING_INTENTS.chatSend, z.object({ text: z.string().max(4000) }), ({ text }) => ready().chat.send(text));
  host.intent(
    ONBOARDING_INTENTS.chatAction,
    z.object({ surfaceId: z.string(), componentId: z.string(), dataModel: z.record(z.string(), z.unknown()) }),
    (args) => ready().chat.action(args as Parameters<OnboardingChat["action"]>[0]),
  );
  host.intent(ONBOARDING_INTENTS.chatStop, z.object({}).passthrough(), () => ready().chat.stop());
  host.intent(ONBOARDING_INTENTS.start, z.object({}).passthrough(), async () => {
    const { draft: current } = ready();
    await host.saveSettings(integrationSettingsSchema.parse(current.draft));
  });

  return {
    name: ONBOARDING_MODULE,
    bootstrapped(): void {
      draft = new OnboardingDraft(host.settings, suggestions, (value) => {
        host.publish(ONBOARDING_DRAFT_TOPIC, value);
        chat?.refresh();
      });
      const current = draft;
      chat = new OnboardingChat({
        draft: current,
        scan: () => scanMachine(current.draft, { suggestions, check: (settings) => check(settings) }),
        readiness: () => check(current.draft),
        launch,
        publish: (value) => host.publish(ONBOARDING_CHAT_TOPIC, value),
        emit: (value) => host.emit(ONBOARDING_CHAT_STREAM_EVENT, value),
        ...(options.connection === undefined ? {} : { connection: options.connection }),
      });
      host.publish(ONBOARDING_DRAFT_TOPIC, current.topic);
      chat.refresh();
      begin();
    },
    reload(): void {
      if (draft !== undefined) host.publish(ONBOARDING_DRAFT_TOPIC, draft.topic);
      chat?.refresh();
    },
    shutdown(): void {
      chat?.shutdown();
    },
  };
}
