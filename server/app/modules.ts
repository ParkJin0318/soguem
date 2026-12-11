import type { AppHost, AppModule } from "../core/host/host.ts";
import type { ServerAddons } from "../core/host/addons.ts";
import { SESSION_ENGINE, install as installSessionEngine, type SessionEngine } from "../core/session/engine.ts";
import { install as installCalendar } from "../feature/calendar/module.ts";
import { MODULE_CATALOG, type BuiltinModuleID, type ModuleID } from "../../shared/catalog.ts";
import { SERVER_ADDONS } from "../../addons/server.ts";
import { install as installGenui } from "../feature/genui/module.ts";
import { install as installDevices } from "../feature/devices/module.ts";
import { install as installDesktop } from "../feature/desktop/module.ts";
import { install as installBrowser } from "../feature/browser/module.ts";
import { install as installMeetings } from "../feature/meetings/install.ts";
import { install as installGit } from "../feature/git/module.ts";
import { install as installLearning } from "../feature/learning/module.ts";
import { install as installPlugins } from "../feature/plugins/module.ts";
import { install as installSessions } from "../feature/sessions/module.ts";
import { install as installUsage } from "../feature/usage/module.ts";
import { SETTINGS_FORM_MODULE, install as installSettingsForm } from "./settings-form.ts";
import { install as installAgentBase } from "./agent-base.ts";
import { install as installAppUpdate } from "./app-update.ts";
import { install as installTerminalCli } from "./terminal-cli.ts";
import { install as installTerminalMcp } from "./terminal-mcp.ts";
import { install as installTerminalPacks } from "./terminal-packs.ts";
import { install as installWiki } from "../feature/wiki/module.ts";
import { install as installRemote } from "../feature/remote/module.ts";
import { install as installKnowledge } from "../core/knowledge/module.ts";
import { install as installGateway } from "../core/gateway/module.ts";
import { install as installCliSystem } from "./cli-system.ts";
import { install as installOnboarding } from "./onboarding/module.ts";

const INSTALLERS: Record<BuiltinModuleID, (host: AppHost) => AppModule[]> = {
  sessions: (host) => {
    const engine = sessionEngine(host);
    return [...engine.fresh, installSessions(host, engine.module, { prewarm: true })];
  },
  calendar: (host) => [installCalendar(host)],
  learning: (host) => [installLearning(host)],
  wiki: (host) => [installWiki(host)],
  plugins: (host) => [installPlugins(host)],
  git: (host) => [installGit(host)],
  usage: (host) => [installUsage(host)],
  meetings: (host) => [installMeetings(host)],
  genui: (host) => {
    const engine = host.module<SessionEngine>(SESSION_ENGINE);
    return engine === undefined ? [] : [installGenui(engine)];
  },
  devices: (host) => {
    const engine = host.module<SessionEngine>(SESSION_ENGINE);
    return engine === undefined ? [] : [installDevices(host, engine)];
  },
  desktop: (host) => {
    const engine = host.module<SessionEngine>(SESSION_ENGINE);
    return engine === undefined ? [] : [installDesktop(host, engine)];
  },
  browser: (host) => {
    const engine = host.module<SessionEngine>(SESSION_ENGINE);
    return engine === undefined ? [] : [installBrowser(host, engine)];
  },
  remote: (host) => host.module<SessionEngine>(SESSION_ENGINE) === undefined ? [] : [installRemote(host)],
};

const ORDER: readonly BuiltinModuleID[] = [
  "sessions", "genui", "devices", "desktop", "browser", "remote", "calendar", "wiki", "plugins", "git", "usage", "meetings", "learning",
];

function sessionEngine(host: AppHost): { module: SessionEngine; fresh: AppModule[] } {
  const existing = host.module<SessionEngine>(SESSION_ENGINE);
  if (existing !== undefined) return { module: existing, fresh: [] };
  const module = installSessionEngine(host, { probeModels: true, modelsChanged: () => void host.module(SETTINGS_FORM_MODULE)?.reload?.() });
  return { module, fresh: [module] };
}

export interface InstallModulesOptions {
  autoSetup?: boolean;
}

export function installModules(host: AppHost, addons: ServerAddons = SERVER_ADDONS, options: InstallModulesOptions = {}): void {
  const enabled = new Set<ModuleID>(host.enabledModules);
  if (host.enabledModules.length > 0) host.use(installKnowledge(host));
  for (const id of ORDER) {
    if (!enabled.has(id)) continue;
    for (const module of INSTALLERS[id](host)) host.use(module);
    for (const module of addons.extensions[id]?.(host) ?? []) host.use(module);
  }
  for (const spec of MODULE_CATALOG) {
    const install = Object.hasOwn(INSTALLERS, spec.id) ? undefined : addons.modules[spec.id];
    if (install === undefined || !enabled.has(spec.id)) continue;
    for (const module of install(host)) host.use(module);
  }
  host.use(installAgentBase(host, { probeModels: true, changed: () => void host.module(SETTINGS_FORM_MODULE)?.reload?.() }));
  host.use(installSettingsForm(host, options.autoSetup === true ? { autoSetup: true } : {}));
  if (host.onboarding) host.use(installOnboarding(host));
  host.use(installAppUpdate(host));
  host.use(installTerminalPacks(host));
  host.use(installTerminalCli(host));
  host.use(installTerminalMcp(host));
  host.use(installGateway(host));
  host.use(installCliSystem(host));
}
