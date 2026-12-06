import { ClientRegistry } from "./clients.ts";
import { homedir } from "node:os";
import { z } from "zod";
import {
  CLI_INTENT_PREFIX, type CliCall, type IntentHandler, type RemoteListener, type RemoteListenerOptions, type StreamHandler,
} from "../../../shared/protocol/daemon.ts";
import {
  INTEGRATION_SETTINGS_ID, integrationSettingsSchema, newIntegrationSettings, type IntegrationSettings,
} from "../../../shared/models/integration-settings.ts";
import type { LocalStore } from "../data/local-store.ts";
import { McpHttpEndpoints, MCP_PATH } from "../../../drivers/index.ts";
import type { AssembleInput, BaseServices } from "./services.ts";
import { MODULE_CATALOG, resolveModules, type ModuleID } from "../../../shared/catalog.ts";
import { visibleSidebar } from "../../../shared/sidebar.ts";
import { AppNotifier } from "./notifier.ts";
import { LOCALE_TOPIC, type AppStateValue, type LocaleStateValue } from "../../../shared/protocol/app.ts";
import { t, type Locale } from "../../../shared/i18n.ts";
import { errorMessage } from "../../../shared/strings.ts";

export interface AppModule {
  readonly name: string;
  bootstrapped?(): void | Promise<void>;
  assembled?(services: BaseServices): void | Promise<void>;
  reload?(): void | Promise<void>;
  clientQuitting?(): void | Promise<void>;
  shutdown?(): void | Promise<void>;
}

export interface HostServer {
  publish(topic: string, value: unknown): void;
  emit(topic: string, value: unknown): void;
  registerIntent(name: string, handler: IntentHandler): void;
  registerStream?(name: string, handler: StreamHandler): void;
  registerRoute?(prefix: string, handler: (request: Request) => Response | Promise<Response>): void;
  readonly port?: number;
  openRemote?(options: RemoteListenerOptions): RemoteListener;
}

export interface AppHostInit {
  server: HostServer;
  store: LocalStore;
  backup?: (target: string) => void;
  dataDirectory?: string;
  assemble: (input: AssembleInput) => BaseServices;
  defaultSettings?: () => IntegrationSettings;
  home?: string;
  restart?: () => void;
  locale?: (locale: Locale) => void;
}

const APP_TOPIC = "app";
const SETTINGS_TOPIC = "settings";

export class AppHost {
  readonly store: LocalStore;
  readonly notifier: AppNotifier;
  readonly clients = new ClientRegistry();

  private readonly server: HostServer;
  private readonly assembleFn: (input: AssembleInput) => BaseServices;
  private readonly defaultSettingsFn: () => IntegrationSettings;
  private readonly restartFn: (() => void) | undefined;
  private readonly backupFn: ((target: string) => void) | undefined;
  private readonly localeFn: ((locale: Locale) => void) | undefined;
  readonly dataDirectory: string | undefined;
  readonly enabledModules: readonly ModuleID[];
  readonly home: string;
  private onboardingValue: boolean;

  private settingsValue: IntegrationSettings = newIntegrationSettings();
  private settingsLoaded = false;
  private servicesValue: BaseServices | undefined;

  private readonly modules: AppModule[] = [];
  private readonly blockers: (() => boolean)[] = [];
  private readonly lastPublished = new Map<string, string>();
  private readonly cliHandlers = new Map<string, IntentHandler>();

  private bootstrapped = false;
  private bootstrapping: Promise<void> | undefined;
  private error: string | undefined;
  private reloading: Promise<void> | undefined;
  private queuedReload: Promise<void> | undefined;
  private closed = false;

  constructor(init: AppHostInit) {
    this.server = init.server;
    this.store = init.store;
    this.assembleFn = init.assemble;
    this.defaultSettingsFn = init.defaultSettings ?? (() => newIntegrationSettings());
    this.restartFn = init.restart;
    this.backupFn = init.backup;
    this.localeFn = init.locale;
    this.dataDirectory = init.dataDirectory;
    const saved = this.store.fetch("setting", INTEGRATION_SETTINGS_ID, integrationSettingsSchema);
    this.onboardingValue = saved === null;
    this.enabledModules = saved === null ? [] : saved.modules;
    if (saved !== null) this.localeFn?.(saved.locale);
    this.notifier = new AppNotifier({
      emit: (topic, value) => this.emit(topic, value),
      reload: () => this.reload(),
    });

    this.home = init.home ?? homedir();
    McpHttpEndpoints.shared.configure(() => this.serverURL);
    this.server.registerRoute?.(MCP_PATH, (request) => McpHttpEndpoints.shared.handle(request));

    this.intent("settings.save", z.object({ settings: integrationSettingsSchema }), ({ settings }) => this.saveSettings(settings));
  }

  get settings(): IntegrationSettings {
    return this.settingsValue;
  }

  get services(): BaseServices | undefined {
    return this.servicesValue;
  }

  servicesAs<T>(): (BaseServices & T) | undefined {
    return this.servicesValue as (BaseServices & T) | undefined;
  }

  get onboarding(): boolean {
    return this.onboardingValue;
  }

  publish(topic: string, value: unknown): void {
    const serialized = JSON.stringify(value) ?? "null";
    if (this.lastPublished.get(topic) === serialized) return;
    this.lastPublished.set(topic, serialized);
    this.server.publish(topic, value);
  }

  emit(topic: string, value: unknown): void {
    this.server.emit(topic, value);
  }

  intent<A, R>(name: string, schema: z.ZodType<A>, handler: (args: A) => R | Promise<R>): void {
    this.registerChecked(name, schema, (args) => handler(args));
  }

  stream(name: string, handler: StreamHandler): void {
    this.server.registerStream?.(name, handler);
  }

  route(prefix: string, handler: (request: Request) => Response | Promise<Response>): void {
    this.server.registerRoute?.(prefix, handler);
  }

  openRemote(options: RemoteListenerOptions): RemoteListener | undefined {
    return this.server.openRemote?.(options);
  }

  get serverURL(): string | undefined {
    const port = this.server.port;
    return port === undefined || port === 0 ? undefined : `http://127.0.0.1:${port}`;
  }

  cli<A, R>(name: string, schema: z.ZodType<A>, handler: (args: A, call: CliCall) => R | Promise<R>): void {
    const checked = this.registerChecked(`${CLI_INTENT_PREFIX}${name}`, schema, (args, call) => handler(args, call ?? quietCall()));
    this.cliHandlers.set(name, checked);
  }

  callCli(name: string, args: unknown, call?: CliCall): Promise<unknown> {
    const handler = this.cliHandlers.get(name);
    if (handler === undefined) return Promise.reject(new Error(`알 수 없는 연산입니다: ${name}`));
    return handler(args, call);
  }

  private registerChecked<A, R>(name: string, schema: z.ZodType<A>, handler: (args: A, call?: CliCall) => R | Promise<R>): IntentHandler {
    const checked: IntentHandler = async (args, call) => {
      const parsed = schema.safeParse(args);
      if (!parsed.success) {
        const paths = [...new Set(parsed.error.issues.map((issue) => issue.path.join(".")).filter((path) => path !== ""))];
        const where = paths.length === 0 ? "" : `: ${paths.join(", ")}`;
        throw new Error(t("Invalid arguments ({name}){where}", { name, where }));
      }
      return handler(parsed.data, call);
    };
    this.server.registerIntent(name, checked);
    return checked;
  }

  use(module: AppModule): void {
    if (this.modules.some((existing) => existing.name === module.name)) {
      throw new Error(t("Module already installed: {name}", { name: module.name }));
    }
    this.modules.push(module);
  }

  module<T extends AppModule>(name: string): T | undefined {
    return this.modules.find((module) => module.name === name) as T | undefined;
  }

  reload(): Promise<void> {
    if (this.reloading === undefined) {
      const run = this.runReload().finally(() => {
        if (this.reloading === run) this.reloading = undefined;
      });
      this.reloading = run;
      return run;
    }
    this.queuedReload ??= this.reloading.then(() => {
      this.queuedReload = undefined;
      return this.reload();
    });
    return this.queuedReload;
  }

  private async runReload(): Promise<void> {
    this.publishOwnState();
    if (this.servicesValue === undefined) return;
    for (const module of [...this.modules]) {
      try {
        await module.reload?.();
      } catch (error) {
        console.error(`[host] ${module.name} 모듈의 스냅샷 갱신 실패: ${errorMessage(error)}`);
      }
    }
  }

  private publishOwnState(): void {
    const services = this.servicesValue;
    const enabled = new Set<ModuleID>(this.enabledModules);
    const state: AppStateValue = {
      bootstrapped: this.bootstrapped,
      onboarding: this.onboardingValue,
      modules: MODULE_CATALOG.map((spec) => ({
        id: spec.id, title: spec.title, description: spec.description,
        requires: [...spec.requires], enabled: enabled.has(spec.id),
      })),
      sections: MODULE_CATALOG.filter((spec) => enabled.has(spec.id))
        .flatMap((spec) => spec.sections.map((section) => ({ id: section.id, group: section.group }))),
      sidebar: visibleSidebar(this.settingsValue.sidebar, this.enabledModules),
      ...(services?.vaultNotice === undefined ? {} : { vaultNotice: services.vaultNotice }),
      meetingNotices: services?.meetingNotices ?? [],
      ...(this.error === undefined ? {} : { error: this.error }),
    };
    this.publish(APP_TOPIC, state);
    if (this.settingsLoaded) this.publish(SETTINGS_TOPIC, this.settingsValue);
    const locale: LocaleStateValue = { locale: this.settingsValue.locale };
    this.publish(LOCALE_TOPIC, locale);
  }

  // First-time setup has no saved settings yet; the language picked there applies at once and is saved with the rest at the end.
  previewLocale(locale: Locale): void {
    if (!this.onboardingValue || locale === this.settingsValue.locale) return;
    this.settingsValue = { ...this.settingsValue, locale };
    this.localeFn?.(locale);
    this.publishOwnState();
  }

  bootstrap(): Promise<void> {
    if (this.bootstrapped) return Promise.resolve();
    this.bootstrapping ??= this.runBootstrap().finally(() => {
      this.bootstrapping = undefined;
    });
    return this.bootstrapping;
  }

  private async runBootstrap(): Promise<void> {
    this.error = undefined;
    this.publishOwnState();
    await new Promise<void>((resolve) => { setTimeout(resolve, 0); });
    try {
      this.settingsValue = this.store.fetch("setting", INTEGRATION_SETTINGS_ID, integrationSettingsSchema)
        ?? this.defaultSettingsFn();
      this.settingsLoaded = true;
      this.localeFn?.(this.settingsValue.locale);
      await this.assembleNow();
      for (const module of [...this.modules]) await module.bootstrapped?.();
      this.bootstrapped = true;
    } catch (error) {
      this.bootstrapped = false;
      this.error = t("Startup failed: {error}", { error: errorMessage(error) });
    }
    await this.reload();
  }

  private async assembleNow(): Promise<void> {
    const services = this.assembleFn({
      settings: this.settingsValue, store: this.store, notifier: this.notifier,
      modules: new Set(this.modules.map((module) => module.name)),
      clients: this.clients,
    });
    this.servicesValue = services;
    for (const module of [...this.modules]) await module.assembled?.(services);
  }

  async saveSettings(next: IntegrationSettings): Promise<void> {
    await this.bootstrapping;
    const saved: IntegrationSettings = { ...next, id: INTEGRATION_SETTINGS_ID, modules: resolveModules(next.modules) };
    const wasOnboarding = this.onboardingValue;
    const modulesChanged = wasOnboarding || saved.modules.join(",") !== this.enabledModules.join(",");
    if (modulesChanged && !wasOnboarding && this.blockers.some((blocked) => blocked())) {
      throw new Error(t("You can't change the enabled features while recording. Stop the recording, then save again."));
    }
    this.store.upsert("setting", saved);
    this.settingsValue = saved;
    this.settingsLoaded = true;
    this.onboardingValue = false;
    this.localeFn?.(saved.locale);
    if (modulesChanged && this.restartFn !== undefined) {
      this.restartFn();
      return;
    }
    if (!this.bootstrapped) return this.bootstrap();
    if (!this.blockers.some((blocked) => blocked())) await this.assembleNow();
    await this.reload();
  }

  async reassemble(): Promise<void> {
    await this.bootstrapping;
    if (!this.bootstrapped) return;
    if (!this.blockers.some((blocked) => blocked())) await this.assembleNow();
    await this.reload();
  }

  get idle(): boolean {
    return !this.blockers.some((blocked) => blocked());
  }

  backup(target: string): boolean {
    if (this.backupFn === undefined) return false;
    this.backupFn(target);
    return true;
  }

  blockReassembly(predicate: () => boolean): void {
    this.blockers.push(predicate);
  }

  restart(): boolean {
    if (this.restartFn === undefined) return false;
    this.restartFn();
    return true;
  }

  async clientQuitting(): Promise<void> {
    for (const module of [...this.modules]) {
      try {
        await module.clientQuitting?.();
      } catch (error) {
        console.error(`[host] ${module.name} 모듈이 앱 종료를 매듭짓지 못했습니다: ${errorMessage(error)}`);
      }
    }
  }

  async shutdown(): Promise<void> {
    if (this.closed) return;
    this.closed = true;
    for (const module of [...this.modules].reverse()) {
      try {
        await module.shutdown?.();
      } catch (error) {
        console.error(`[host] ${module.name} 모듈 종료 실패: ${errorMessage(error)}`);
      }
    }
    try {
      this.servicesValue?.wiki?.close();
    } catch {
    }
  }
}

export function quietCall(): CliCall {
  return { log: () => {}, signal: new AbortController().signal };
}
