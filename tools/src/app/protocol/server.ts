export interface ServerSetupArgs {
  vaultPath?: string;
  modules?: string[];
  models?: boolean;
}

export interface AppServerSetup {
  saved: boolean;
  restarting: boolean;
  vaultPath: string;
  modules: string[];
  jobs: { id: string; state: "running" | "done" | "failed"; detail: string }[];
}

export const APP_PACK_LINK_STATES = ["linked", "missing", "off", "appOnly", "blocked", "unknown"] as const;
export type AppPackLinkState = (typeof APP_PACK_LINK_STATES)[number];

export interface AppPackLinkRow {
  name: string;
  state: AppPackLinkState;
  label: string;
  link: string;
  target: string;
  detail?: string;
}

export interface AppAgentPackRow {
  name: string;
  state: "linked" | "missing" | "stale" | "blocked";
  label: string;
  path: string;
  detail?: string;
}

export interface AppAgentPacks {
  agent: string;
  directory: string;
  rows: AppAgentPackRow[];
  created?: string[];
  removed?: string[];
  failed?: string[];
}

export interface AppPackLinks {
  skillsDir: string;
  packsRoot: string;
  rows: AppPackLinkRow[];
  stale: string[];
  created?: string[];
  removed?: string[];
  failed?: string[];
  agents?: AppAgentPacks[];
}
