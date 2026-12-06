import type { CommandDef, Ctx, NamespaceDef } from "../core/command.ts";
import { AppUnavailableError } from "../core/errors.ts";
import { emit } from "../core/output.ts";
import { callApp, protocolMismatch, serverProtocol } from "../app/client.ts";
import {
  SYSTEM_OPERATIONS as OPS, doctorEnvSnapshot, type DoctorArgs, type DoctorCheck, type DoctorStatus, type VoiceSkill,
} from "../app/gateway/system.ts";
import { CLI_PROTOCOL } from "../../../shared/protocol/daemon.ts";

export const voiceCommand: CommandDef = {
  name: "voice",
  summary: "앱 설정의 말투 스킬을 본다 — 팩 스킬이 부를 스킬 이름과 그 폴더",
  usage: "soguem voice",
  details: "말투 스킬은 앱 설정(공통 > Claude)에서 정한다. 비었으면 skill 이 null 이고 부르는 스킬은 말투 단계를 건너뛴다. "
    + "path 는 전역(~/.claude/skills·~/.agents/skills)이나 앱에 실린 팩에서 그 스킬의 SKILL.md 를 찾았을 때만 있다.",
  examples: ["soguem voice", "soguem voice --format json"],
  async run(ctx: Ctx): Promise<void> {
    const value = await callApp<VoiceSkill>(OPS.voice, {});
    emit({
      label: "voice", data: value,
      compact: (d) => d.skill === null ? "말투 스킬 없음 — 앱 설정의 「말투 스킬」이 비어 있습니다" : `${d.skill}\n${d.path ?? "(폴더를 찾지 못했습니다)"}`,
    }, ctx.out);
  },
};

export const doctorCommand: CommandDef = {
  name: "doctor",
  summary: "서버·프록시·CA·도구 상태를 진단한다",
  usage: "soguem doctor [env]",
  details: "인자를 주면 해당 그룹만 검사한다. 실패 항목이 있으면 exit code 1.",
  examples: ["soguem doctor", "soguem doctor env"],
  async run(ctx: Ctx): Promise<void> {
    const group = ctx.positional[0];
    const env = !group || group === "env";
    const args: DoctorArgs = { ...(group ? { group } : {}), ...(env ? { shell: doctorEnvSnapshot(process.env) } : {}) };
    let results: DoctorCheck[];
    try {
      results = await callApp<DoctorCheck[]>(OPS.doctor, args);
      if (env) results.splice(results[0]?.name === "server" ? 1 : 0, 0, protocolCheck(serverProtocol() ?? null));
    } catch (error) {
      if (!(error instanceof AppUnavailableError)) throw error;
      results = [{ name: "server", status: "fail", detail: error.message, ...(error.hint ? { hint: error.hint } : {}) }];
      ctx.exitCode = error.exitCode;
    }
    if (ctx.out.format === "json") {
      ctx.io.stdout(`${JSON.stringify(results, null, 2)}\n`);
    } else {
      ctx.io.stdout(`${renderChecks(results)}\n`);
    }
    if (ctx.exitCode === undefined && results.some((r) => r.status === "fail")) ctx.exitCode = 1;
  },
};

function protocolCheck(server: number | null): DoctorCheck {
  const mismatch = protocolMismatch(server);
  if (mismatch === undefined) return { name: "protocol", status: "ok", detail: `계약 판 ${CLI_PROTOCOL} (서버·CLI 같음)` };
  return { name: "protocol", status: "warn", detail: `계약 판 서버 ${server ?? "표시 없음"} · CLI ${CLI_PROTOCOL}`, hint: mismatch };
}

const ICON: Record<DoctorStatus, string> = { ok: "✔", warn: "!", fail: "✖", skip: "–" };

export function renderChecks(results: DoctorCheck[]): string {
  const width = Math.max(...results.map((r) => r.name.length));
  const lines: string[] = [];
  for (const r of results) {
    lines.push(`${ICON[r.status]} ${r.name.padEnd(width)}  ${r.detail}`);
    if (r.hint) lines.push(`  ${" ".repeat(width)}  → ${r.hint}`);
  }
  const failed = results.filter((r) => r.status === "fail").length;
  const skipped = results.filter((r) => r.status === "skip").length;
  lines.push("");
  lines.push(failed === 0 ? `모든 검사 통과 (건너뜀 ${skipped})` : `실패 ${failed}건 · 건너뜀 ${skipped}`);
  return lines.join("\n");
}

export function makePermissionsCommand(namespaces: () => NamespaceDef[]): CommandDef {
  return {
    name: "permissions",
    summary: "읽기 전용 커맨드용 Claude Code 권한 규칙을 생성한다",
    usage: "soguem permissions [--format json]",
    details: "출력을 .claude/settings.json 의 permissions.allow 에 넣으면 조회 커맨드에서 승인 프롬프트가 사라진다.",
    async run(ctx: Ctx): Promise<void> {
      const rules = namespaces()
        .flatMap((ns) =>
          ns.commands
            .filter((cmd) => !cmd.mutating && !cmd.writesApp)
            .map((cmd) => `Bash(soguem ${ns.name ? `${ns.name} ` : ""}${cmd.name}:*)`),
        );

      emit(
        {
          label: "permissions",
          data: rules,
          summary: (d) => `읽기 전용 규칙 ${d.length}개`,
          compact: (d) => d.join("\n"),
        },
        ctx.out,
      );
    },
  };
}

export function makeCommandsCommand(namespaces: () => NamespaceDef[]): CommandDef {
  return {
    name: "commands",
    summary: "사용 가능한 모든 커맨드를 나열한다 (--format json이면 기계 판독용)",
    usage: "soguem commands [--format json]",
    details: "플러그인 스킬 문서 생성과 기능 발견에 쓰인다.",
    async run(ctx: Ctx): Promise<void> {
      const data = namespaces().map((ns) => ({
        namespace: ns.name,
        summary: ns.summary,
        commands: ns.commands.map((cmd) => ({
          name: ns.name ? `${ns.name} ${cmd.name}` : cmd.name,
          summary: cmd.summary,
          usage: cmd.usage,
          mutating: cmd.mutating ?? false,
          writesApp: cmd.writesApp ?? false,
          flags: (cmd.flags ?? []).map((f) => ({
            name: f.name, type: f.type, description: f.description,
            ...(f.alias ? { alias: f.alias } : {}),
            ...(f.required ? { required: true } : {}),
            ...(f.choices ? { choices: f.choices } : {}),
            ...(f.default ? { default: f.default } : {}),
          })),
        })),
      }));

      emit(
        {
          label: "commands",
          data,
          summary: (d) => `${d.reduce((n, ns) => n + ns.commands.length, 0)}개 커맨드`,
          compact: (d) =>
            d
              .flatMap((ns) => [
                `# ${ns.namespace || "(최상위)"} — ${ns.summary}`,
                ...ns.commands.map((c) => `  ${c.usage.padEnd(52)} ${c.summary}${c.mutating ? " [쓰기]" : c.writesApp ? " [앱 쓰기]" : ""}`),
                "",
              ])
              .join("\n")
              .trimEnd(),
        },
        ctx.out,
      );
    },
  };
}
