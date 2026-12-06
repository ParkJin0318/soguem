import { z } from "zod";
import type { ISODate } from "../../../shared/time.ts";
import type { PackFrontmatter } from "../../../shared/frontmatter.ts";
import { t } from "../../../shared/i18n.ts";

const optionalString = z.string().nullish().transform((value) => value ?? undefined);

export const packManifestSchema = z.object({
  name: z.string(),
  description: optionalString,
  version: optionalString,
  author: z.object({ name: optionalString, email: optionalString }).nullish().transform((value) => value ?? undefined),
});
export type PackManifest = z.infer<typeof packManifestSchema>;

export interface PackCompanionFile {
  readonly relPath: string;
  readonly filePath: string;
  readonly size: number;
}

export const PACK_DOCUMENT_KINDS = ["agent", "skill"] as const;
export type PackDocumentKind = (typeof PACK_DOCUMENT_KINDS)[number];

export function packDocumentKindDisplayName(kind: PackDocumentKind): string {
  return { agent: t("Agent"), skill: t("Skill") }[kind];
}

export type PackScope = "pack" | "user";

export const USER_SCOPE_ID = "~/.claude";


export function userScopeTitle(): string {
  return t("Global");
}

export interface PackDocumentSummary {
  readonly id: string;
  readonly packID: string;
  readonly kind: PackDocumentKind;
  readonly name: string;
  readonly summary?: string;
  readonly frontmatter: PackFrontmatter;
  readonly filePath: string;
  readonly modifiedAt: ISODate;
  readonly companions: PackCompanionFile[];
}

export interface PackSnapshot {
  readonly id: string;
  readonly scope: PackScope;
  readonly root: string;
  readonly title?: string;
  readonly manifest?: PackManifest;
  readonly agents: PackDocumentSummary[];
  readonly skills: PackDocumentSummary[];
}

const canonical = (text: string) => text.normalize("NFC");

export function searchHits(packs: readonly PackSnapshot[], query: string): PackDocumentSummary[] {
  const q = canonical(query.toLowerCase());
  if (q === "") return [];
  return packs.flatMap((pack) => [...pack.agents, ...pack.skills]).filter((document) =>
    canonical(document.name.toLowerCase()).includes(q) || (document.summary !== undefined && canonical(document.summary.toLowerCase()).includes(q)));
}

export function findDocument(id: string, packs: readonly PackSnapshot[]): PackDocumentSummary | null {
  for (const pack of packs) {
    const found = [...pack.agents, ...pack.skills].find((document) => canonical(document.id) === canonical(id));
    if (found) return found;
  }
  return null;
}
