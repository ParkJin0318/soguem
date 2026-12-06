import { errorMessage } from "../strings.ts";

export class WtError extends Error {
  readonly hint?: string;
  readonly exitCode: number;

  constructor(message: string, opts: { hint?: string; exitCode?: number } = {}) {
    super(message);
    this.name = "WtError";
    this.hint = opts.hint;
    this.exitCode = opts.exitCode ?? 1;
  }
}

export class UsageError extends WtError {
  constructor(message: string, hint?: string) {
    super(message, { hint, exitCode: 2 });
    this.name = "UsageError";
  }
}

export class AuthError extends WtError {
  constructor(message: string, hint?: string) {
    super(message, { hint, exitCode: 3 });
    this.name = "AuthError";
  }
}

export class AppUnavailableError extends WtError {
  constructor(message: string, hint?: string) {
    super(message, { hint, exitCode: 4 });
    this.name = "AppUnavailableError";
  }
}

export class DryRunAbort extends WtError {
  constructor(message: string) {
    super(message, { exitCode: 0 });
    this.name = "DryRunAbort";
  }
}

export class ApiError extends WtError {
  readonly service: string;
  readonly status: number;
  readonly url: string;
  readonly body: string;

  constructor(args: { service: string; status: number; url: string; body: string; hint?: string }) {
    const preview = args.body.length > 600 ? `${args.body.slice(0, 600)}…` : args.body;
    super(`${args.service} API ${args.status} — ${redactUrl(args.url)}\n${preview}`, {
      hint: args.hint ?? hintForStatus(args.service, args.status),
      exitCode: args.status === 401 || args.status === 403 ? 3 : 1,
    });
    this.name = "ApiError";
    this.service = args.service;
    this.status = args.status;
    this.url = args.url;
    this.body = args.body;
  }
}

function hintForStatus(service: string, status: number): string | undefined {
  switch (status) {
    case 401:
      return `${service} 자격증명이 없거나 만료되었습니다. \`soguem auth login ${service.toLowerCase()}\`로 다시 등록하세요.`;
    case 403:
      return `${service} 토큰에 권한/스코프가 부족합니다. \`soguem doctor\`로 현재 토큰이 가진 접근 범위를 확인하세요.`;
    case 404:
      return "대상이 없거나 토큰 소유자에게 보이지 않습니다. 키/ID와 접근 권한을 확인하세요.";
    case 429:
      return "레이트 리밋에 걸렸습니다. --limit을 줄이거나 잠시 후 재시도하세요(자동 재시도는 이미 소진).";
    default:
      return status >= 500 ? "원격 서비스 장애입니다. 잠시 후 재시도하세요." : undefined;
  }
}

export function redactUrl(url: string): string {
  try {
    const u = new URL(url);
    for (const key of [...u.searchParams.keys()]) {
      if (/token|key|secret|password|auth/i.test(key)) u.searchParams.set(key, "«redacted»");
    }
    return u.toString();
  } catch {
    return url;
  }
}

export interface CliFailure {
  ok: false;
  error: string;
  hint?: string;
  exitCode?: number;
  dryRun?: true;
}

export function cliFailure(error: unknown): CliFailure {
  if (error instanceof DryRunAbort) return { ok: false, error: error.message, exitCode: 0, dryRun: true };
  if (error instanceof WtError) {
    return { ok: false, error: error.message, ...(error.hint !== undefined ? { hint: error.hint } : {}), exitCode: error.exitCode };
  }
  return { ok: false, error: errorMessage(error) };
}

export function cliError(failure: Omit<CliFailure, "ok">): WtError {
  if (failure.dryRun === true) return new DryRunAbort(failure.error);
  switch (failure.exitCode) {
    case 2: return new UsageError(failure.error, failure.hint);
    case 3: return new AuthError(failure.error, failure.hint);
    case 4: return new AppUnavailableError(failure.error, failure.hint);
    default: return new WtError(failure.error, { hint: failure.hint, exitCode: failure.exitCode ?? 1 });
  }
}
