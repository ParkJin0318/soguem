export interface PluginCompanionValue {
  relPath: string;
  filePath: string;
  sizeLabel: string;
}

export interface PluginDocumentSummaryValue {
  id: string;
  packID: string;
  kind: "agent" | "skill";
  kindLabel: string;
  name: string;
  summary?: string;
  filePath: string;
  modifiedAt: string;
  chips: string[];
  lists: { label: string; items: string[] }[];
  unknown: { key: string; text: string }[];
  companions: PluginCompanionValue[];
}

export interface PluginPackValue {
  id: string;
  scope: "pack" | "user";
  title: string;
  root: string;
  version?: string;
  description?: string;
  countsLabel: string;
  agents: PluginDocumentSummaryValue[];
  skills: PluginDocumentSummaryValue[];
}

export interface PluginsStateValue {
  catalog: PluginPackValue[] | null;
  users: PluginPackValue[];
  refreshing: boolean;
}

export interface PluginDocumentArgs {
  id: string;
}

export interface PluginDocumentValue {
  id: string;
  body: string;
}

export interface PluginSearchArgs {
  query: string;
}
