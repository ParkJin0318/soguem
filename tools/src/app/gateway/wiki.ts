export const WIKI_OPERATIONS = {
  check: "wiki.check",
  index: "wiki.index",
  verify: "wiki.verify",
  lint: "wiki.lint",
  add: "wiki.add",
  extract: "wiki.extract",
  transcribe: "wiki.transcribe",
  setup: "wiki.setup",
  hookPage: "wiki.hookPage",
  hookGit: "wiki.hookGit",
  hookAgent: "wiki.hookAgent",
} as const;

export const WIKI_VAULT_FILE = "vault.json";

export const WIKI_SETUP_GROUPS = ["extract", "transcribe", "web"] as const;
export type WikiSetupGroup = (typeof WIKI_SETUP_GROUPS)[number];

export interface WikiVaultArgs {
  vault?: string;
}

export interface WikiCheckArgs extends WikiVaultArgs {
  git?: boolean;
}

export type WikiProblem = {
  path: string;
  line: number;
  msg: string;
};

export interface WikiCheckReply {
  problems: WikiProblem[];
  rendered: string;
}

export interface WikiIndexReply {
  path: string;
  pages: number;
}

export interface WikiVerifyArgs extends WikiVaultArgs {
  pages?: string[];
  all?: boolean;
}

export type WikiFinding = {
  path: string;
  line: number;
  layer: string;
  level: string;
  msg: string;
};

export interface WikiVerifyReply {
  pages: number;
  findings: WikiFinding[];
  rendered: string;
}

export interface WikiLintArgs extends WikiVaultArgs {
  top?: number;
}

export interface WikiLintPair {
  a: string;
  b: string;
  score: number;
  a_heading: string;
  b_heading: string;
}

export interface WikiLintReport {
  orphans: string[];
  unsourced: string[];
  mentions: { src: string; dst: string; title: string; count: number }[];
  one_way: [string, string][];
  same_title: [string, string][];
  duplicates: WikiLintPair[];
  near: WikiLintPair[];
  notes: string[];
}

export interface WikiLintReply {
  report: WikiLintReport;
  rendered: string;
}

export interface WikiAddArgs extends WikiVaultArgs {
  source: string;
  slug?: string;
  origin?: string;
  ocr?: boolean;
  rename?: Record<string, string>;
}

export interface WikiAddResult {
  item: string;
  files: string[];
  record: Record<string, string | number>;
  notes: string[];
}

export interface WikiAddReply {
  result: WikiAddResult;
  rendered: string;
}

export interface WikiToolArgs {
  args: string[];
}

export interface WikiToolReply {
  code: number;
  stdout: string;
}

export interface WikiSetupArgs {
  only?: WikiSetupGroup[];
}

export interface WikiSetupReply {
  lines: string[];
}

export interface WikiPageHookEvent {
  session_id?: string;
  agent_id?: string;
  tool_input?: { file_path?: string };
}

export interface WikiHookPageArgs {
  event: WikiPageHookEvent;
}

export interface WikiHookReply {
  code: number;
  stdout?: string;
  stderr?: string;
}

export interface WikiHookAgentArgs {
  agent: string;
  event: "page" | "report";
  payload: unknown;
  text?: string;
}

export interface WikiHookAgentReply extends WikiHookReply {
  defer?: { key: string; text: string };
}

export interface WikiHookGitArgs {
  start: string;
}

export type WikiGitHookState = "not-vault" | "not-git" | "current" | "installed" | "updated" | "foreign";

export interface WikiHookGitReply {
  state: WikiGitHookState;
  path?: string;
  note?: string;
}
