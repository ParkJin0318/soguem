import type { CommandDef, NamespaceDef } from "../core/command.ts";
import { emit } from "../core/output.ts";
import { callApp } from "../app/client.ts";
import { APP_OPERATIONS, type AppPackLinks } from "../app/protocol.ts";

function linksText(value: AppPackLinks): string {
  const lines = [`링크 자리  ${value.skillsDir}`, `팩 자리  ${value.packsRoot === "" ? "(모름 — 앱 설정의 soguem 레포를 확인하세요)" : value.packsRoot}`];
  if (value.rows.length > 0) {
    lines.push("");
    const width = Math.max(...value.rows.map((row) => row.name.length));
    for (const row of value.rows) lines.push(`  ${row.name.padEnd(width)}  ${row.label}${row.detail === undefined ? "" : ` — ${row.detail}`}`);
  }
  for (const link of value.created ?? []) lines.push(`만듦  ${link}`);
  for (const link of value.removed ?? []) lines.push(`지움  ${link}`);
  for (const link of value.stale) lines.push(`지울 링크  ${link}`);
  for (const failure of value.failed ?? []) lines.push(`실패  ${failure}`);
  for (const other of value.agents ?? []) {
    lines.push("", `${other.agent} 의 플러그인 자리  ${other.directory}`);
    const span = Math.max(0, ...other.rows.map((row) => row.name.length));
    for (const row of other.rows) lines.push(`  ${row.name.padEnd(span)}  ${row.label}${row.detail === undefined ? "" : ` — ${row.detail}`}`);
    for (const name of other.created ?? []) lines.push(`지음  ${name}`);
    for (const name of other.removed ?? []) lines.push(`거둠  ${name}`);
    for (const failure of other.failed ?? []) lines.push(`실패  ${failure}`);
  }
  const pending = value.created === undefined && (value.rows.some((row) => row.state === "missing") || value.stale.length > 0
    || (value.agents ?? []).some((other) => other.rows.some((row) => row.state === "missing" || row.state === "stale")));
  if (pending) lines.push("", "맞추려면 soguem packs link");
  return lines.join("\n");
}

const status: CommandDef = {
  name: "status",
  summary: "터미널 에이전트에 싣는 팩(claude 의 ~/.claude/skills/<팩> 링크·agy 의 플러그인)의 지금을 본다",
  usage: "soguem packs status",
  details: "팩마다 실림·링크 없음·끔(앱 설정)·앱 세션에만·막힘(같은 이름의 다른 것)을 보인다. 아무것도 바꾸지 않는다.",
  examples: ["soguem packs status", "soguem packs status --format json"],
  async run(ctx) {
    const value = await callApp<AppPackLinks>(APP_OPERATIONS.packsStatus, {});
    emit({ label: "packs-status", data: value, summary: (d) => `팩 ${d.rows.length}개`, compact: linksText }, ctx.out);
  },
};

const link: CommandDef = {
  name: "link",
  summary: "서버에 팩 링크를 맞추게 한다 — 켠 팩은 만들고 끈 팩·없어진 팩의 링크는 지운다",
  usage: "soguem packs link",
  details: "서버가 기동 때와 설정을 저장할 때 스스로 하는 일을 지금 한다. 지우는 것은 팩 이름(soguem·soguem-…)이고 어떤 레포의 packs/ 의 같은 이름 폴더를 가리키는 링크와 이름을 바꾸기 전의 soguem-pack- 링크뿐이다 — 진짜 폴더와 남이 만든 링크는 건드리지 않는다. 설치 스크립트가 끝에 부른다.",
  writesApp: true,
  examples: ["soguem packs link", "soguem packs link --format json"],
  async run(ctx) {
    const value = await callApp<AppPackLinks>(APP_OPERATIONS.packsLink, {});
    emit({ label: "packs-link", data: value, summary: (d) => `만듦 ${d.created?.length ?? 0} · 지움 ${d.removed?.length ?? 0}`, compact: linksText }, ctx.out);
    if ((value.failed?.length ?? 0) > 0 || (value.agents ?? []).some((other) => (other.failed?.length ?? 0) > 0)) ctx.exitCode = 1;
  },
};

export const packsNamespace: NamespaceDef = {
  name: "packs",
  summary: "앱 밖 터미널 에이전트(claude·agy)에 싣는 스킬 팩 — 상태·맞추기",
  commands: [status, link],
};
