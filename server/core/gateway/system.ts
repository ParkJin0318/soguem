import { existsSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { z } from "zod";
import {
  DOCTOR_GROUPS, DOCTOR_SHELL_ENV, SYSTEM_OPERATIONS as OPS, doctorEnvSnapshot, type DoctorCheck, type VoiceSkill,
} from "../../../tools/src/app/gateway/system.ts";
import { WtError } from "../../../shared/protocol/cli-errors.ts";
import { runDoctor } from "../data/integrations/core/doctor.ts";
import { supportDirectory } from "../data/paths.ts";
import { agentUserScopes } from "../engine/agents.ts";
import type { AppHost } from "../host/host.ts";
import { serverPacksRoot } from "../session/packs.ts";
import type { Gateway } from "./gateway.ts";

export function register(gateway: Gateway, host: AppHost): void {
  gateway.op(OPS.voice, z.object({}), (): VoiceSkill => {
    const skill = host.settings.voiceSkill.trim();
    return skill === "" ? { skill: null, path: null } : { skill, path: voiceSkillPath(skill) };
  });

  gateway.op(OPS.doctor, z.object({ group: z.string().optional(), shell: z.record(z.string(), z.string()).optional() }), async ({ group, shell }): Promise<DoctorCheck[]> => {
    if (group && !(DOCTOR_GROUPS as readonly string[]).includes(group)) {
      throw new WtError(`알 수 없는 검사 그룹: ${group}`, { hint: `${DOCTOR_GROUPS.join(", ")} 중 하나입니다.` });
    }
    const checks = await runDoctor(group || undefined);
    return !group || group === "env" ? [serverCheck(), ...(shell !== undefined ? [shellCheck(shell)] : []), ...checks] : checks;
  });
}

export function shellCheck(shell: Record<string, string>, env: Record<string, string | undefined> = process.env): DoctorCheck {
  const known = new Map(DOCTOR_SHELL_ENV.map((entry) => [entry.names[0] as string, entry]));
  const ours = doctorEnvSnapshot(env);
  const compared = Object.entries(shell).filter(([name]) => known.has(name));
  if (compared.length === 0) return { name: "env.shell", status: "ok", detail: "셸에 건 프록시·CA env 가 없습니다" };
  const differ = compared.filter(([name, theirs]) => ours[name] !== theirs);
  if (differ.length === 0) return { name: "env.shell", status: "ok", detail: `셸과 서버가 같습니다 (${compared.map(([name]) => name).join(", ")})` };
  const told = differ.map(([name, theirs]) => ours[name] === undefined ? `${name} 셸에만 있음` : `${name} 셸 ${masked(theirs)} · 서버 ${masked(ours[name]!)}`);
  return {
    name: "env.shell",
    status: "warn",
    detail: told.join(", "),
    hint: "서버는 launchd 가 띄워 셸의 env 를 물려받지 않습니다 — 커맨드는 서버의 값으로 돕니다. 서버에 주려면 `launchctl setenv <이름> <값>` 뒤 `soguem server restart --confirm` 하세요(launchctl setenv 는 재부팅하면 사라집니다).",
  };
}

function masked(value: string): string {
  return value.replace(/\/\/[^/@\s]+@/, "//***@");
}

export function voiceSkillPath(skill: string, home: string = homedir(), packsRoot: string = serverPacksRoot()): string | null {
  const split = skill.indexOf(":");
  const candidates = split < 0
    ? agentUserScopes(home).map((scope) => join(scope.root, "skills", skill))
    : [join(packsRoot, skill.slice(0, split), "skills", skill.slice(split + 1))];
  return candidates.find((dir) => existsSync(join(dir, "SKILL.md"))) ?? null;
}

function serverCheck(): DoctorCheck {
  return { name: "server", status: "ok", detail: `pid ${process.pid} · ${supportDirectory()}` };
}
