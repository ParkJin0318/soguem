import { existsSync, statSync } from "node:fs";
import type { SettingsPacksValue } from "../../shared/protocol/app.ts";
import { packCatalog, serverPacksRoot } from "../core/session/packs.ts";
import { APP_ONLY_PACKS } from "../core/data/pack-links.ts";
import { t } from "../../shared/i18n.ts";

const note = (): string => t("Skill packs loaded into sessions the app starts and into agents in Terminal outside the app (claude links ~/.claude/skills/<pack>, agy uses ~/.gemini/config/plugins/<pack>). A pack you turn off is left out of sessions that start after you save; running sessions keep it. Check Terminal's current state with soguem packs status.");
const appOnlyNote = (): string => t("Loaded only into sessions the app starts, not linked into Terminal. Its tools exist only inside the app process.");

export function settingsPacks(root: string = serverPacksRoot()): SettingsPacksValue {
  if (!isDirectory(root)) {
    return {
      root, note: note(),
      problem: t("{root} doesn't exist. If this app was built before packs were bundled, update to a new build. Without it, sessions start without packs.", { root }),
      packs: [],
    };
  }
  const packs = packCatalog(root).map((pack) => (APP_ONLY_PACKS.includes(pack.name)
    ? { ...pack, description: pack.description === "" ? appOnlyNote() : `${pack.description} ${appOnlyNote()}` }
    : pack));
  if (packs.length === 0) {
    return {
      root, note: note(),
      problem: t("{root} has no packs (folders containing .claude-plugin/plugin.json).", { root }),
      packs: [],
    };
  }
  return { root, note: note(), packs };
}

function isDirectory(path: string): boolean {
  try {
    return existsSync(path) && statSync(path).isDirectory();
  } catch {
    return false;
  }
}
