import { UsageError } from "../core/errors.ts";
import type { Ctx } from "../core/command.ts";
import { localMinuteStamp } from "../../../shared/time-text.ts";

export function shortID(id: string): string {
  return /^[0-9A-F]{8}-/i.test(id) ? id.slice(0, 8) : id;
}

export function requireID(ctx: Ctx, usage: string): string {
  const id = ctx.positional[0];
  if (!id) throw new UsageError("id 가 필요합니다.", `예: ${usage} — id 는 목록 커맨드가 보여 준 앞 여덟 자로 충분합니다.`);
  return id;
}

export function localTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  return localMinuteStamp(date);
}

export function durationText(seconds: number | undefined): string {
  if (seconds === undefined) return "";
  const minutes = Math.trunc(seconds / 60);
  return minutes >= 60 ? `${Math.trunc(minutes / 60)}시간 ${minutes % 60}분` : `${minutes}분`;
}
