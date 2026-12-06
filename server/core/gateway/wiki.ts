import { existsSync } from "node:fs";
import { z } from "zod";
import {
  WIKI_OPERATIONS as OPS, WIKI_SETUP_GROUPS,
  type WikiAddReply, type WikiCheckReply, type WikiHookAgentReply, type WikiHookGitReply, type WikiHookReply, type WikiIndexReply,
  type WikiLintReply, type WikiSetupReply, type WikiToolReply,
  type WikiVerifyReply,
} from "../../../tools/src/app/gateway/wiki.ts";
import { UsageError, WtError } from "../../../shared/protocol/cli-errors.ts";
import type { CliCall } from "../../../shared/protocol/daemon.ts";
import { callerDirectory, fromCaller } from "../data/integrations/core/call.ts";
import { Ingest } from "../data/integrations/wiki/add.ts";
import { checkVault, problemText } from "../data/integrations/wiki/check.ts";
import { ensureGitHook, pageHook, pageHookNote } from "../data/integrations/wiki/hook.ts";
import { serverAgents } from "../engine/agents.ts";
import { AGENT_KINDS } from "../../../shared/session/agent-protocol.ts";
import { writeIndex } from "../data/integrations/wiki/index-page.ts";
import { knowledgePairs, lintText, lintVault, type LintKnowledge } from "../data/integrations/wiki/lint.ts";
import { lineSplitter, streamTool, toolsFolder, type PythonTool } from "../data/integrations/wiki/python.ts";
import { prepareWikiTools } from "../data/integrations/wiki/prepare.ts";
import { openVault, relativePath, type Vault } from "../data/integrations/wiki/vault.ts";
import { Verifier, verifyText } from "../data/integrations/wiki/verify.ts";
import { userToolPath } from "../data/process-runner.ts";
import type { AppHost } from "../host/host.ts";
import type { KnowledgeModule } from "../knowledge/module.ts";
import type { Gateway } from "./gateway.ts";
import { errorMessage } from "../../../shared/strings.ts";

const KNOWLEDGE_MODULE = "knowledge";

const EXTERNAL: readonly [string, string][] = [
  ["/Applications/LibreOffice.app/Contents/MacOS/soffice", "LibreOffice — 슬라이드·오피스 파일을 PDF·HTML 로 (brew install --cask libreoffice)"],
  ["pandoc", "pandoc — docx 를 HTML 로 (brew install pandoc)"],
  ["pdftotext", "poppler — 슬라이드 PDF 의 한글 폰트 확인 (brew install poppler)"],
  ["ffmpeg", "ffmpeg — 전사의 길이 측정·빈 구간 자르기 (brew install ffmpeg)"],
];

const vaultArg = { vault: z.string().optional() };

function vaultOf(given: string | undefined): Vault {
  return openVault(given, callerDirectory());
}

export function register(gateway: Gateway, host: AppHost): void {
  gateway.op(OPS.check, z.object({ ...vaultArg, git: z.boolean().optional() }), (args): WikiCheckReply => {
    const problems = checkVault(vaultOf(args.vault), { git: args.git !== false });
    return { problems, rendered: [...problems.map(problemText), problems.length > 0 ? `위반 ${problems.length}건` : "위반 없음"].join("\n") };
  });

  gateway.op(OPS.index, z.object(vaultArg), (args): WikiIndexReply => {
    const vault = vaultOf(args.vault);
    const written = writeIndex(vault);
    return { path: relativePath(vault, written.path), pages: written.pages };
  });

  gateway.op(OPS.verify, z.object({ ...vaultArg, pages: z.array(z.string()).optional(), all: z.boolean().optional() }), (args): WikiVerifyReply => {
    const vault = vaultOf(args.vault);
    const verifier = new Verifier(vault);
    let pages: string[];
    if (args.all === true) pages = verifier.allPages();
    else if (args.pages !== undefined && args.pages.length > 0) {
      pages = args.pages.map((page) => fromCaller(page));
      const bad = pages.filter((page) => !(existsSync(page) && verifier.isPage(page)));
      if (bad.length > 0) throw new UsageError(`위키 쪽이 아닙니다: ${bad.join(" ")}`, `쪽은 ${vault.rules.wiki.dir}/<갈래 폴더>/<slug>.html 입니다.`);
    } else pages = verifier.changedPages();
    if (pages.length === 0) return { pages: 0, findings: [], rendered: "검증할 쪽이 없다 (HEAD 와 달라진 위키 쪽이 없다)" };
    const findings = verifier.findings(pages);
    return { pages: pages.length, findings, rendered: verifyText(vault, pages, findings) };
  });

  gateway.op(OPS.lint, z.object({ ...vaultArg, top: z.number().optional() }), async (args): Promise<WikiLintReply> => {
    const vault = vaultOf(args.vault);
    const top = args.top ?? 20;
    const report = await lintVault(vault, { top, pairs: knowledgePairs(vault, lintKnowledge(host)) });
    return { report, rendered: lintText(vault, report, top) };
  });

  gateway.op(OPS.add, z.object({
    ...vaultArg, source: z.string(), slug: z.string().optional(), origin: z.string().optional(), ocr: z.boolean().optional(),
    rename: z.record(z.string(), z.string()).optional(),
  }), async (args, call): Promise<WikiAddReply> => {
    const vault = vaultOf(args.vault);
    const source = /^https?:\/\//i.test(args.source) || args.source.startsWith("~") ? args.source : fromCaller(args.source);
    let result;
    try {
      result = await new Ingest(vault).add(source, {
        ...(args.slug !== undefined ? { slug: args.slug } : {}),
        ...(args.origin !== undefined ? { origin: args.origin } : {}),
        ocr: args.ocr === true, ...(args.rename !== undefined ? { rename: args.rename } : {}), signal: call.signal,
      });
    } catch (error) {
      throw new WtError(`넣지 못했다: ${errorMessage(error)}`);
    }
    const raw = vault.rules.raw!.dir;
    return {
      result,
      rendered: [
        `${raw}/${result.item} (${result.record.kind}, ${result.record.via})`, ...result.files.map((file) => `  ${file}`), ...result.notes.map((note) => `  주의: ${note}`),
        "다음: source 쪽을 쓰고 soguem wiki index → soguem wiki check",
      ].join("\n"),
    };
  });

  const toolArgs = z.object({ args: z.array(z.string()) });
  gateway.op(OPS.extract, toolArgs, (args, call) => passTool("doc_extract", args.args, call));
  gateway.op(OPS.transcribe, toolArgs, (args, call) => passTool("transcribe", args.args, call));

  gateway.op(OPS.setup, z.object({ only: z.array(z.enum(WIKI_SETUP_GROUPS)).optional() }), async (args, call): Promise<WikiSetupReply> => {
    const groups = args.only === undefined || args.only.length === 0 ? WIKI_SETUP_GROUPS : args.only;
    const lines: string[] = [`스크립트 ${toolsFolder()}`];
    const done = await prepareWikiTools(groups, { step: (step) => call.log(`▸ ${step.label}`), signal: call.signal });
    lines.push(...done.map((step) => `${step.tool}  ${step.label} 갖춤`));
    for (const [command, what] of EXTERNAL) {
      const found = command.startsWith("/") ? existsSync(command) : Bun.which(command, { PATH: userToolPath() }) !== null;
      lines.push(`${found ? "있음" : "없음"}  ${what}`);
    }
    return { lines };
  });

  gateway.op(OPS.hookPage, z.object({
    event: z.object({
      session_id: z.string().optional(), agent_id: z.string().optional(), tool_input: z.object({ file_path: z.string().optional() }).optional(),
    }),
  }), (args): WikiHookReply => pageHook(args.event));

  gateway.op(OPS.hookAgent, z.object({
    agent: z.enum(AGENT_KINDS), event: z.enum(["page", "report"]), payload: z.unknown(), text: z.string().optional(),
  }), (args): WikiHookAgentReply => {
    const dialect = serverAgents().get(args.agent).hooks;
    if (dialect === undefined) return { code: 0 };
    if (args.event === "report") return dialect.inject(args.text);
    const edit = dialect.edit(args.payload);
    if (edit === undefined) return dialect.afterEdit(undefined);
    const note = pageHookNote({
      ...(edit.conversation !== undefined ? { session_id: edit.conversation } : {}),
      ...(edit.subagent !== undefined ? { agent_id: edit.subagent } : {}),
      tool_input: { file_path: fromCaller(edit.path) },
    });
    const { deferred, ...reply } = dialect.afterEdit(note);
    const key = (edit.conversation ?? "").replace(/[^A-Za-z0-9_-]/g, "");
    return { ...reply, ...(deferred === true && note !== undefined && key !== "" ? { defer: { key, text: note.text } } : {}) };
  });

  gateway.op(OPS.hookGit, z.object({ start: z.string() }), (args): WikiHookGitReply => ensureGitHook(fromCaller(args.start)));

}

async function passTool(tool: PythonTool, argv: readonly string[], call: CliCall): Promise<WikiToolReply> {
  let stdout = "";
  const lines = lineSplitter((line) => call.log(line));
  const code = await streamTool(tool, argv, { stdout: (text) => { stdout += text; }, stderr: (text) => lines.write(text) }, {
    cwd: callerDirectory(), signal: call.signal,
  });
  lines.flush();
  return { code, stdout };
}

function lintKnowledge(host: AppHost): LintKnowledge {
  const knowledge = (): KnowledgeModule => {
    const found = host.module<KnowledgeModule>(KNOWLEDGE_MODULE);
    if (found === undefined) throw new WtError("soguem 서버에 지식 검색이 아직 없다(온보딩 전)");
    return found;
  };
  return { sync: (args) => knowledge().syncNow(args), pairs: (args) => knowledge().pairs(args) };
}
