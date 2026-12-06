import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { z } from "zod";
import { scanPacks, scanUserScopes } from "./pack-catalog.ts";
import { agentUserScopes } from "../../core/engine/agents.ts";
import { splitFrontmatter } from "../../../shared/frontmatter.ts";
import { findDocument, searchHits, type PackSnapshot } from "./pack-models.ts";
import type { BaseServices } from "../../core/host/services.ts";
import type { AppHost, AppModule } from "../../core/host/host.ts";
import { pluginPackValue } from "./plugin-values.ts";
import type { PluginDocumentValue, PluginPackValue, PluginsStateValue } from "../../../shared/protocol/plugins.ts";
import { characters, trimWhitespacesAndNewlines } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

export const PLUGINS_TOPIC = "plugins";

const documentUnreadableMessage = (): string => t("Couldn't read the document.");

export interface PluginsOptions {
  home?: string;
}

export function install(host: AppHost, options: PluginsOptions = {}): AppModule {
  return new PluginsModule(host, options);
}

class PluginsModule implements AppModule {
  readonly name = "plugins";

  private services: BaseServices | undefined;
  private packs: PackSnapshot[] | null = null;
  private packValues: PluginPackValue[] | null = null;
  private userValues: PluginPackValue[] = [];
  private packsRefreshing = false;
  private bootstrappedOnce = false;

  constructor(private readonly host: AppHost, private readonly options: PluginsOptions) {
    host.intent("plugins.refresh", z.unknown(), () => this.refreshPlugins());
    host.intent("plugins.document", z.object({ id: z.string() }), ({ id }) => this.pluginDocument(id));
    host.intent("plugins.search", z.object({ query: z.string() }), ({ query }) => this.pluginSearch(query));
  }

  assembled(services: BaseServices): void {
    this.services = services;
    this.publish();
    if (this.bootstrappedOnce) void this.refreshPlugins();
  }

  bootstrapped(): void {
    this.bootstrappedOnce = true;
  }

  reload(): void {
    this.publish();
  }

  private publish(): void {
    const plugins: PluginsStateValue = {
      catalog: this.packValues,
      users: this.userValues,
      refreshing: this.packsRefreshing,
    };
    this.host.publish(PLUGINS_TOPIC, plugins);
  }

  async refreshPlugins(): Promise<void> {
    const root = this.services?.packsRoot;
    if (root === undefined) {
      this.packs = null;
      this.packValues = null;
      this.userValues = [];
      this.publish();
      return;
    }
    this.packsRefreshing = true;
    this.publish();
    await new Promise<void>((resolve) => { setTimeout(resolve, 0); });
    let catalog: PackSnapshot[];
    try {
      catalog = scanPacks(root);
    } catch {
      catalog = [];
    }
    let users: PackSnapshot[];
    try {
      users = scanUserScopes(agentUserScopes(this.options.home ?? homedir()));
    } catch {
      users = [];
    }
    if (this.services?.packsRoot !== root) return;
    this.packs = [...catalog, ...users];
    this.packValues = catalog.map(pluginPackValue);
    this.userValues = users.map(pluginPackValue);
    this.packsRefreshing = false;
    this.publish();
  }

  private pluginDocument(id: string): PluginDocumentValue {
    const document = findDocument(id, this.packs ?? []);
    if (document === null) throw new Error(documentUnreadableMessage());
    let text: string;
    try {
      text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(readFileSync(document.filePath));
    } catch {
      throw new Error(documentUnreadableMessage());
    }
    return { id: document.id, body: splitFrontmatter(text).body };
  }

  private pluginSearch(query: string): string[] {
    const trimmed = trimWhitespacesAndNewlines(query);
    if (characters(trimmed).length < 2) return [];
    return searchHits(this.packs ?? [], trimmed).map((document) => document.id);
  }
}
