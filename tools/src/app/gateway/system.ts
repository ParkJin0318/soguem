export const SYSTEM_OPERATIONS = {
  doctor: "system.doctor",
  serverStatus: "system.server.status",
  serverStop: "system.server.stop",
  serverRestart: "system.server.restart",
  voice: "system.voice",
} as const;

export interface VoiceSkill {
  skill: string | null;
  path: string | null;
}

export const DOCTOR_GROUPS = ["env"] as const;

export type DoctorStatus = "ok" | "warn" | "fail" | "skip";

export interface DoctorCheck {
  name: string;
  status: DoctorStatus;
  detail: string;
  hint?: string;
}

export interface DoctorArgs {
  group?: string;
  shell?: Record<string, string>;
}

export const DOCTOR_SHELL_ENV: readonly { names: readonly [string, ...string[]]; secret?: true }[] = [
  { names: ["HTTPS_PROXY", "https_proxy"] },
  { names: ["HTTP_PROXY", "http_proxy"] },
  { names: ["NO_PROXY", "no_proxy"] },
  { names: ["NODE_TLS_REJECT_UNAUTHORIZED"] },
  { names: ["NODE_EXTRA_CA_CERTS"] },
  { names: ["SOGUEM_CLI_CA_BUNDLE"] },
  { names: ["SOGUEM_CLI_CA_AUTO"] },
  { names: ["SOGUEM_CLI_CACHE_DIR"] },
];

export function doctorEnvSnapshot(env: Record<string, string | undefined>): Record<string, string> {
  return Object.fromEntries(DOCTOR_SHELL_ENV.flatMap((entry) => {
    const value = entry.names.map((name) => env[name]).find((found) => found !== undefined && found !== "");
    return value === undefined ? [] : [[entry.names[0], entry.secret === true ? "set" : value]];
  }));
}

export interface ServerStatus {
  label: string;
  installed: boolean;
  loaded: boolean;
  home: string;
  reachable: boolean;
  pid?: number;
  attended?: number;
  startedAt?: string;
  build?: string;
}

export interface ServerConfirmArgs {
  confirm?: boolean;
}

export interface ServerLeaving {
  label: string;
  pid: number;
}
