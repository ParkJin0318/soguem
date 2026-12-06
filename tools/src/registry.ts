import { renderFlag, type CommandDef, type NamespaceDef } from "./core/command.ts";
import { GLOBAL_FLAGS } from "./core/globals.ts";
import { calendarNamespace } from "./commands/calendar.ts";
import { meetingNamespace } from "./commands/meeting.ts";
import { knowledgeNamespace } from "./commands/knowledge.ts";
import { wikiNamespace } from "./commands/wiki.ts";
import { serverNamespace } from "./commands/server.ts";
import { packsNamespace } from "./commands/packs.ts";
import { sessionNamespace } from "./commands/session.ts";
import { remoteNamespace } from "./commands/remote.ts";
import { doctorCommand, makeCommandsCommand, makePermissionsCommand, voiceCommand } from "./commands/system.ts";
import { ADDON_NAMESPACES } from "../../addons/tools.ts";
import pkg from "../package.json";

export const VERSION = pkg.version;

export const NAMESPACES: NamespaceDef[] = [
  calendarNamespace, meetingNamespace, knowledgeNamespace, wikiNamespace, serverNamespace, remoteNamespace, packsNamespace, sessionNamespace,
  ...ADDON_NAMESPACES,
];

export const TOP_LEVEL: CommandDef[] = [
  doctorCommand,
  voiceCommand,
  makeCommandsCommand(allNamespaces),
  makePermissionsCommand(allNamespaces),
];

export function allNamespaces(): NamespaceDef[] {
  return [{ name: "", summary: "최상위 커맨드", commands: TOP_LEVEL }, ...NAMESPACES];
}

export function findCommand(ns: string, name: string): CommandDef | undefined {
  return allNamespaces().find((candidate) => candidate.name === ns)?.commands.find((cmd) => cmd.name === name);
}

export function globalHelp(): string {
  return `soguem — soguem 앱 데이터와 vault 작업용 CLI (v${VERSION})

사용법:
  soguem <namespace> <command> [args] [flags]
  soguem <command> [args] [flags]

네임스페이스:
${NAMESPACES.map((ns) => `  ${ns.name.padEnd(11)} ${ns.summary}`).join("\n")}

최상위 커맨드:
${TOP_LEVEL.map((c) => `  ${c.name.padEnd(10)} ${c.summary}`).join("\n")}

공통 플래그:
${GLOBAL_FLAGS.map(renderFlag).join("\n")}

기능 목록 전체: soguem commands            (기계 판독: soguem commands --format json)
문제 진단:      soguem doctor`;
}
