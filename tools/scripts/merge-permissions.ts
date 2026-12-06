#!/usr/bin/env bun
import { existsSync, readFileSync, writeFileSync, copyFileSync } from "node:fs";

const target = process.argv[2];
if (!target) {
  console.error("사용법: soguem permissions --format json | bun tools/scripts/merge-permissions.ts <settings.json 경로>");
  process.exit(2);
}

const rulesJson = await Bun.stdin.text();
let rules: string[];
try {
  rules = JSON.parse(rulesJson) as string[];
} catch {
  console.error("표준입력에서 규칙 JSON 배열을 읽지 못했습니다. `soguem permissions --format json | …` 형태로 실행하세요.");
  process.exit(2);
}

interface Settings {
  permissions?: { allow?: string[]; [key: string]: unknown };
  [key: string]: unknown;
}

const settings: Settings = existsSync(target) ? (JSON.parse(readFileSync(target, "utf8")) as Settings) : {};

if (existsSync(target)) {
  const backup = `${target}.bak`;
  copyFileSync(target, backup);
  console.log(`백업: ${backup}`);
}

const existing = settings.permissions?.allow ?? [];
const added = rules.filter((rule) => !existing.includes(rule));

settings.permissions = { ...settings.permissions, allow: [...existing, ...added] };
writeFileSync(target, `${JSON.stringify(settings, null, 2)}\n`);

console.log(`${target}: 규칙 ${added.length}개 추가 (기존 ${existing.length}개 유지)`);
if (added.length > 0) console.log(added.map((rule) => `  + ${rule}`).join("\n"));
