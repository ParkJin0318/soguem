import {
  frontmatterKeyDisplayName, frontmatterMaxTurns, frontmatterMcpServers, frontmatterModel, frontmatterPermissionMode,
  frontmatterSkills, frontmatterTools, unknownFields,
} from "../../../shared/frontmatter.ts";
import { packDocumentKindDisplayName, userScopeTitle, type PackDocumentSummary, type PackSnapshot } from "./pack-models.ts";
import type { PluginDocumentSummaryValue, PluginPackValue } from "../../../shared/protocol/plugins.ts";
import { t } from "../../../shared/i18n.ts";

export function pluginPackValue(pack: PackSnapshot): PluginPackValue {
  return {
    id: pack.id,
    scope: pack.scope,
    title: pack.scope === "user" ? pack.title ?? userScopeTitle() : pack.id,
    root: pack.root,
    ...(pack.manifest?.version === undefined ? {} : { version: pack.manifest.version }),
    ...(pack.manifest?.description === undefined ? {} : { description: pack.manifest.description }),
    countsLabel: t("{agentsCount, plural, one {# agent} other {# agents}} · {skillsCount, plural, one {# skill} other {# skills}}", { agentsCount: pack.agents.length, skillsCount: pack.skills.length }),
    agents: pack.agents.map(documentValue),
    skills: pack.skills.map(documentValue),
  };
}

function documentValue(document: PackDocumentSummary): PluginDocumentSummaryValue {
  const frontmatter = document.frontmatter;
  const chips: string[] = [];
  const model = frontmatterModel(frontmatter);
  if (model !== null) chips.push(`${frontmatterKeyDisplayName("model")} ${model}`);
  const maxTurns = frontmatterMaxTurns(frontmatter);
  if (maxTurns !== null) chips.push(`${frontmatterKeyDisplayName("maxTurns")} ${maxTurns}`);
  const mode = frontmatterPermissionMode(frontmatter);
  if (mode !== null) chips.push(`${frontmatterKeyDisplayName("permissionMode")} ${mode}`);

  const lists = ([
    ["tools", frontmatterTools(frontmatter)],
    ["skills", frontmatterSkills(frontmatter)],
    ["mcpServers", frontmatterMcpServers(frontmatter)],
  ] as const)
    .filter(([, items]) => items.length > 0)
    .map(([key, items]) => ({ label: frontmatterKeyDisplayName(key), items: [...items] }));

  return {
    id: document.id,
    packID: document.packID,
    kind: document.kind,
    kindLabel: packDocumentKindDisplayName(document.kind),
    name: document.name,
    ...(document.summary === undefined ? {} : { summary: document.summary }),
    filePath: document.filePath,
    modifiedAt: document.modifiedAt,
    chips,
    lists,
    unknown: unknownFields(frontmatter).map((field) => ({
      key: field.key,
      text: field.value.kind === "scalar" ? field.value.value : field.value.items.join(", "),
    })),
    companions: document.companions.map((file) => ({
      relPath: file.relPath, filePath: file.filePath, sizeLabel: byteCountLabel(file.size),
    })),
  };
}

export function byteCountLabel(bytes: number): string {
  if (bytes < 1000) return t("{bytes, plural, one {# byte} other {# bytes}}", { bytes });
  if (bytes < 1_000_000) return `${Math.round(bytes / 1000)}KB`;
  if (bytes < 1_000_000_000) return `${trimZero((bytes / 1_000_000).toFixed(1))}MB`;
  return `${trimZero((bytes / 1_000_000_000).toFixed(2))}GB`;
}

function trimZero(text: string): string {
  return text.replace(/\.0+$/, "");
}
