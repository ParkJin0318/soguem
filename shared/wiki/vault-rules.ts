import { z } from "zod";
import { errorMessage } from "../strings.ts";

export const VAULT_RULES_FILE = "vault.json";

const attributes = z.record(z.string(), z.array(z.string()));
const pattern = z.string().refine((value) => {
  try {
    new RegExp(value);
    return true;
  } catch {
    return false;
  }
}, "정규식이 아닙니다");

const rawRulesSchema = z.object({
  dir: z.string().default("raw"),
  manifest: z.string().default("manifest.jsonl"),
  item: pattern,
  manifestFields: z.array(z.string()),
  kinds: z.array(z.string()),
  vias: z.array(z.string()),
  forbiddenExtensions: z.array(z.string()),
  imageExtensions: z.array(z.string()),
  imageMaxBytes: z.number().int().positive(),
  imageMaxEdge: z.number().int().positive(),
  fileMaxBytes: z.number().int().positive(),
  ignore: z.array(z.string()).default([".DS_Store"]),
});

const svgRulesSchema = z.object({
  tags: attributes,
  paintAttributes: z.array(z.string()),
  paint: pattern,
  classes: z.array(z.string()),
});

const wikiRulesSchema = z.object({
  dir: z.string().default("wiki"),
  index: z.string().default("index.html"),
  stylesheet: z.string(),
  lang: z.string().default("ko"),
  types: z.record(z.string(), z.string()),
  typeLabels: z.record(z.string(), z.string()),
  indexTitle: z.string().default("위키 목록"),
  slug: pattern,
  meta: z.object({ type: z.string(), created: z.string(), updated: z.string(), raw: z.string() }),
  requiredMeta: z.array(z.string()),
  sourceType: z.string(),
  rels: z.array(z.string()),
  html: z.object({
    globalAttributes: z.array(z.string()),
    tags: attributes,
    codeClass: pattern,
    svg: svgRulesSchema,
  }),
  frame: z.object({
    headings: z.array(z.string()).default([]),
    headTypes: z.array(z.string()).default([]),
  }).default({ headings: [], headTypes: [] }),
  lint: z.object({
    duplicate: z.number().default(0.94),
    near: z.number().default(0.8),
    mentionTypes: z.array(z.string()).default([]),
  }).default({ duplicate: 0.94, near: 0.8, mentionTypes: [] }),
  structure: z.object({
    sections: z.record(z.string(), z.array(z.string())).default({}),
    linkSection: z.string().optional(),
    titleColonTypes: z.array(z.string()).default([]),
  }).default({ sections: {}, titleColonTypes: [] }),
});

export const vaultRulesSchema = z.object({
  raw: rawRulesSchema.optional(),
  wiki: wikiRulesSchema,
  vaults: z.record(z.string(), z.string()).default({}),
});

export type VaultRules = z.infer<typeof vaultRulesSchema>;
export type WikiRules = VaultRules["wiki"];

export function parseVaultRules(text: string): { rules: VaultRules } | { error: string } {
  let json: unknown;
  try {
    json = JSON.parse(text);
  } catch (error) {
    return { error: `${VAULT_RULES_FILE} 가 JSON 이 아닙니다: ${errorMessage(error)}` };
  }
  const parsed = vaultRulesSchema.safeParse(json);
  if (parsed.success) return { rules: parsed.data };
  const issue = parsed.error.issues[0]!;
  return { error: `${VAULT_RULES_FILE} 의 ${issue.path.join(".") || "(뿌리)"}: ${issue.message}` };
}

export function vaultFrame(rules: VaultRules): { frameHeadings?: string[]; frameHeadTypes?: string[] } | undefined {
  const { headings, headTypes } = rules.wiki.frame;
  if (headings.length === 0 && headTypes.length === 0) return undefined;
  return { ...(headings.length > 0 ? { frameHeadings: headings } : {}), ...(headTypes.length > 0 ? { frameHeadTypes: headTypes } : {}) };
}
