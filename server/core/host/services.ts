import type { ClientRegistry } from "./clients.ts";
import type { IntegrationSettings } from "../../../shared/models/integration-settings.ts";
import type { LocalStore } from "../data/local-store.ts";
import type { WikiIndex } from "../data/wiki/wiki-index.ts";
import type { NotificationSink } from "../domain/notifications.ts";

export interface BaseServices {
  readonly wiki?: WikiIndex;
  readonly vaultNotice?: string;
  readonly packsRoot: string;
  readonly meetingNotices: string[];
}

export interface AssembleInput {
  settings: IntegrationSettings;
  store: LocalStore;
  notifier: NotificationSink & { notice(message: string): Promise<void> };
  modules?: ReadonlySet<string>;
  clients?: ClientRegistry;
}
