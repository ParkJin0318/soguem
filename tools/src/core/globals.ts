import type { FlagSpec } from "./command.ts";

export const GLOBAL_FLAGS: readonly FlagSpec[] = [
  { name: "format", alias: "f", type: "string", choices: ["compact", "json", "md"], default: "compact", description: "출력 형식" },
  { name: "fields", type: "list", description: "json 출력에서 남길 필드 (점 경로 a.b.c)" },
  { name: "limit", alias: "n", type: "number", description: "결과 개수 상한" },
  { name: "spool-threshold", type: "number", default: "800", description: "이 줄 수를 넘으면 파일로 저장 후 경로만 출력" },
  { name: "no-spool", type: "boolean", description: "스풀 비활성 (전체를 그대로 출력)" },
  { name: "confirm", type: "boolean", description: "쓰기 커맨드를 실제로 실행 (없으면 dry-run)" },
  { name: "dry-run", type: "boolean", description: "쓰기 커맨드를 강제로 dry-run" },
  { name: "quiet", alias: "q", type: "boolean", description: "보조 안내문 억제" },
  { name: "help", alias: "h", type: "boolean", description: "도움말" },
  { name: "version", alias: "V", type: "boolean", description: "버전" },
];

export const GLOBAL_ALIASES: Readonly<Record<string, string>> = Object.fromEntries(
  GLOBAL_FLAGS.filter((flag) => flag.alias !== undefined).map((flag) => [flag.alias!, flag.name]),
);
