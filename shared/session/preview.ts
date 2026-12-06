import { jarr, jbool, jget, jint, jobj, jstr, type JSONValue } from "./json-value.ts";
import { errorMessage } from "../strings.ts";
import { t } from "../i18n.ts";

export const LAUNCH_FILE = ".claude/launch.json";
export const PREVIEW_MCP_SERVER = "preview";
export const PREVIEW_SERVER_LIMIT = 5;

export interface LaunchConfiguration {
  name: string;
  runtimeExecutable?: string;
  runtimeArgs?: string[];
  port?: number;
  cwd?: string;
  env?: Record<string, string>;
  autoPort?: boolean;
  program?: string;
  args?: string[];
  url?: string;
}

export interface LaunchFile {
  version?: string;
  autoVerify?: boolean;
  configurations: LaunchConfiguration[];
}

function stripJSONComments(text: string): string {
  let out = "";
  let inString = false;
  for (let index = 0; index < text.length; index += 1) {
    const char = text[index]!;
    const next = text[index + 1];
    if (inString) {
      out += char;
      if (char === "\\") {
        out += next ?? "";
        index += 1;
      } else if (char === "\"") {
        inString = false;
      }
      continue;
    }
    if (char === "\"") {
      inString = true;
      out += char;
    } else if (char === "/" && next === "/") {
      while (index < text.length && text[index] !== "\n") index += 1;
      out += "\n";
    } else if (char === "/" && next === "*") {
      index += 2;
      while (index < text.length && !(text[index] === "*" && text[index + 1] === "/")) index += 1;
      index += 1;
    } else {
      out += char;
    }
  }
  return out.replace(/,(\s*[}\]])/g, "$1");
}

function strings(value: JSONValue | undefined): string[] | undefined {
  const list = jarr(value);
  return list?.flatMap((entry) => (typeof entry === "string" ? [entry] : []));
}

export function parseLaunchFile(text: string): LaunchFile | { error: string } {
  let parsed: JSONValue;
  try {
    parsed = JSON.parse(stripJSONComments(text)) as JSONValue;
  } catch (error) {
    return { error: t("Couldn't read launch.json: {error}", { error: errorMessage(error) }) };
  }
  const configurations = (jarr(jget(parsed, "configurations")) ?? []).flatMap((entry, index): LaunchConfiguration[] => {
    if (jobj(entry) === undefined) return [];
    const env = jobj(jget(entry, "env"));
    const config: LaunchConfiguration = {
      name: jstr(jget(entry, "name")) ?? `server-${index + 1}`,
      ...(jstr(jget(entry, "runtimeExecutable")) !== undefined ? { runtimeExecutable: jstr(jget(entry, "runtimeExecutable"))! } : {}),
      ...(strings(jget(entry, "runtimeArgs")) !== undefined ? { runtimeArgs: strings(jget(entry, "runtimeArgs"))! } : {}),
      ...(jint(jget(entry, "port")) !== undefined ? { port: jint(jget(entry, "port"))! } : {}),
      ...(jstr(jget(entry, "cwd")) !== undefined ? { cwd: jstr(jget(entry, "cwd"))! } : {}),
      ...(env !== undefined ? { env: Object.fromEntries(Object.entries(env).flatMap(([key, value]) => (typeof value === "string" ? [[key, value]] : []))) } : {}),
      ...(jbool(jget(entry, "autoPort")) !== undefined ? { autoPort: jbool(jget(entry, "autoPort"))! } : {}),
      ...(jstr(jget(entry, "program")) !== undefined ? { program: jstr(jget(entry, "program"))! } : {}),
      ...(strings(jget(entry, "args")) !== undefined ? { args: strings(jget(entry, "args"))! } : {}),
      ...(jstr(jget(entry, "url")) !== undefined ? { url: jstr(jget(entry, "url"))! } : {}),
    };
    if (config.runtimeExecutable === undefined && config.program === undefined && config.url === undefined) return [];
    return [config];
  });
  const autoVerify = jbool(jget(parsed, "autoVerify"));
  return {
    ...(jstr(jget(parsed, "version")) !== undefined ? { version: jstr(jget(parsed, "version"))! } : {}),
    ...(autoVerify !== undefined ? { autoVerify } : {}),
    configurations,
  };
}

export function isLocalURL(url: string): boolean {
  try {
    const host = new URL(url).hostname;
    return host === "localhost" || host === "127.0.0.1" || host === "[::1]" || host === "::1";
  } catch {
    return false;
  }
}

export type PreviewServerStatus = "starting" | "running" | "stopped" | "failed";

export interface PreviewServerState {
  name: string;
  status: PreviewServerStatus;
  url?: string;
  port?: number;
  error?: string;
}

export interface PreviewState {
  configurations: string[];
  detected: boolean;
  servers: PreviewServerState[];
  problem?: string;
}

export const previewTopic = (sessionID: string): string => `session.preview:${sessionID}`;
