import { writeFileSync } from "node:fs";
import { absolutePath, assertConfirmed, type CommandDef, type Ctx, type NamespaceDef } from "../core/command.ts";
import { UsageError, WtError } from "../core/errors.ts";
import { emit, renderTable } from "../core/output.ts";
import { callApp } from "../app/client.ts";
import { durationText, localTime, requireID, shortID } from "../app/format.ts";
import { APP_MEETING_PARTS, APP_OPERATIONS, type AppMeeting, type AppMeetingDocument, type AppMeetingExport } from "../app/protocol.ts";

const DEFAULT_LIMIT = 20;

function row(meeting: AppMeeting): Record<string, unknown> {
  return {
    id: shortID(meeting.id),
    at: localTime(meeting.startedAt ?? meeting.scheduledAt),
    length: durationText(meeting.durationSeconds),
    status: meeting.status,
    title: meeting.title,
  };
}

function header(document: AppMeetingDocument): string[] {
  const { meeting } = document;
  const speakers = document.speakers.map((speaker) => (speaker.name ? `${speaker.name}(${speaker.label})` : speaker.label));
  return [
    `# ${meeting.title}`,
    `id: ${meeting.id}`,
    `${localTime(meeting.startedAt ?? meeting.scheduledAt)}${meeting.durationSeconds !== undefined ? ` · ${durationText(meeting.durationSeconds)}` : ""} · ${meeting.status}`,
    ...(speakers.length > 0 ? [`화자: ${speakers.join(", ")}`] : []),
  ];
}

function emitDocument(ctx: Ctx, label: string, document: AppMeetingDocument, empty: string): void {
  emit(
    {
      label,
      data: document,
      whole: true,
      compact: (d) => [...header(d), "", d.text.trim() === "" ? empty : d.text].join("\n"),
    },
    ctx.out,
  );
}

const list: CommandDef = {
  name: "list",
  summary: "미팅을 최근 순으로 나열한다 (검색어를 주면 지식 검색이 찾은 순위가 먼저, 그다음 제목·요약·전사에 낱말이 나온 미팅)",
  usage: "soguem meeting list [검색어] [-n 20]",
  examples: ["soguem meeting list", "soguem meeting list 릴리스 일정 -n 5", "soguem meeting list --format json"],
  async run(ctx) {
    const query = ctx.positional.join(" ").trim();
    const meetings = await callApp<AppMeeting[]>(APP_OPERATIONS.meetingList, {
      ...(query !== "" ? { query } : {}), limit: ctx.out.limit ?? DEFAULT_LIMIT,
    });
    emit(
      {
        label: "meeting-list",
        data: meetings,
        summary: (d) => `미팅 ${d.length}개`,
        compact: (d) => (d.length === 0 ? "미팅이 없습니다." : renderTable(d.map(row), ["id", "at", "length", "status", "title"])),
        md: (d) => d.map((meeting) => `- **${meeting.title}** \`${shortID(meeting.id)}\` — ${localTime(meeting.startedAt ?? meeting.scheduledAt)}${meeting.durationSeconds !== undefined ? ` · ${durationText(meeting.durationSeconds)}` : ""}`).join("\n"),
      },
      ctx.out,
    );
  },
};

const show: CommandDef = {
  name: "show",
  summary: "미팅의 요약이나 전사를 보여 준다",
  usage: "soguem meeting show <id> [--part summary|transcript|all]",
  details: "요약은 앱에 저장된 것이다. 전사는 지금 붙인 화자 이름으로 다시 그린 것이다. 길면 파일로 스풀된다.",
  flags: [{ name: "part", type: "string", choices: APP_MEETING_PARTS, description: "보일 부분", default: "summary" }],
  examples: ["soguem meeting show 1A2B3C4D", "soguem meeting show 1A2B3C4D --part transcript"],
  async run(ctx) {
    const id = requireID(ctx, "soguem meeting show 1A2B3C4D");
    const part = ctx.flags.choice("part", APP_MEETING_PARTS) ?? "summary";
    const document = await callApp<AppMeetingDocument>(APP_OPERATIONS.meetingShow, { id, part });
    emitDocument(ctx, "meeting-show", document, part === "transcript" ? "(전사가 없습니다)" : "(요약이 없습니다)");
  },
};

const exportCommand: CommandDef = {
  name: "export",
  summary: "미팅 하나를 markdown 파일 한 장으로 내보낸다",
  usage: "soguem meeting export <id> [--out <파일>] [--force]",
  details: "머리(일시·길이·화자)·요약·전사를 한 장에 쓴다. --out 이 없으면 지금 디렉터리에 「날짜-제목.md」로 쓴다. "
    + "있는 파일은 덮지 않는다(--force 로 덮는다). 앱의 미팅은 그대로 두고, 내보낸 파일은 앱이 따라가지 않는다.",
  flags: [
    { name: "out", type: "string", description: "이 파일에 쓴다" },
    { name: "force", type: "boolean", description: "있는 파일을 덮어쓴다" },
  ],
  examples: ["soguem meeting export 1A2B3C4D", "soguem meeting export 1A2B3C4D --out ~/Downloads/주간.md"],
  async run(ctx) {
    const id = requireID(ctx, "soguem meeting export 1A2B3C4D");
    const exported = await callApp<AppMeetingExport>(APP_OPERATIONS.meetingExport, { id });
    const path = absolutePath(ctx.flags.str("out") ?? exported.fileName);
    const text = exported.markdown.endsWith("\n") ? exported.markdown : `${exported.markdown}\n`;
    try {
      writeFileSync(path, text, { flag: ctx.flags.bool("force") ? "w" : "wx" });
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "EEXIST") throw error;
      throw new WtError(`이미 있는 파일입니다: ${path}`, { hint: "다른 --out 을 주거나 --force 로 덮어쓰세요." });
    }
    emit(
      { label: "meeting-export", data: { path, meeting: exported.meeting }, compact: (d) => `내보냈습니다: ${d.path}` },
      ctx.out,
    );
  },
};

const rename: CommandDef = {
  name: "rename",
  summary: "미팅 제목을 바꾼다",
  usage: "soguem meeting rename <id> <새 제목>",
  examples: ["soguem meeting rename 1A2B3C4D 주간 릴리스 점검"],
  writesApp: true,
  async run(ctx) {
    const id = requireID(ctx, "soguem meeting rename 1A2B3C4D 새 제목");
    const title = ctx.positional.slice(1).join(" ").trim();
    if (title === "") throw new UsageError("새 제목이 필요합니다.", "예: soguem meeting rename 1A2B3C4D 주간 릴리스 점검");
    const meeting = await callApp<AppMeeting>(APP_OPERATIONS.meetingRename, { id, title });
    emit({ label: "meeting-rename", data: meeting, compact: (d) => `${shortID(d.id)}  ${d.title}` }, ctx.out);
  },
};

const speaker: CommandDef = {
  name: "speaker",
  summary: "화자 라벨에 이름을 붙인다",
  usage: "soguem meeting speaker <id> <라벨> <이름> | --clear",
  details: "라벨은 meeting show 의 「화자」 줄에 괄호로 보인다(나·상대1·화자1). 전사가 새 이름으로 다시 그려진다.",
  flags: [{ name: "clear", type: "boolean", description: "붙인 이름을 지우고 라벨로 되돌린다" }],
  examples: ["soguem meeting speaker 1A2B3C4D 상대1 홍길동", "soguem meeting speaker 1A2B3C4D 상대1 --clear"],
  writesApp: true,
  async run(ctx) {
    const id = requireID(ctx, "soguem meeting speaker 1A2B3C4D 상대1 홍길동");
    const label = ctx.positional[1];
    const name = ctx.positional.slice(2).join(" ").trim();
    const clear = ctx.flags.bool("clear");
    if (!label || (name === "") === !clear) {
      throw new UsageError("라벨과 이름, 또는 라벨과 --clear 가 필요합니다.", "예: soguem meeting speaker 1A2B3C4D 상대1 홍길동");
    }
    const document = await callApp<AppMeetingDocument>(APP_OPERATIONS.meetingRenameSpeaker, { id, label, name: clear ? "" : name });
    emit(
      {
        label: "meeting-speaker",
        data: document,
        compact: (d) => header(d).join("\n"),
      },
      ctx.out,
    );
  },
};

const remove: CommandDef = {
  name: "delete",
  summary: "미팅을 지운다",
  usage: "soguem meeting delete <id> --confirm",
  details: "녹음 파일까지 지우고 되돌릴 수 없다. 내보낸 markdown 파일은 지우지 않는다. 녹음 중인 미팅은 지우지 않는다.",
  mutating: true,
  async run(ctx) {
    const document = await callApp<AppMeetingDocument>(APP_OPERATIONS.meetingShow, { id: requireID(ctx, "soguem meeting delete 1A2B3C4D --confirm") });
    assertConfirmed(ctx, "미팅 삭제 — 녹음 파일까지 (되돌릴 수 없음)", header(document).join("\n"));
    const meeting = await callApp<AppMeeting>(APP_OPERATIONS.meetingDelete, { id: document.meeting.id });
    emit({ label: "meeting-delete", data: meeting, compact: (d) => `지웠습니다: ${shortID(d.id)}  ${d.title}` }, ctx.out);
  },
};

export const meetingNamespace: NamespaceDef = {
  name: "meeting",
  summary: "soguem 앱의 미팅 녹음·요약·전사 (앱이 떠 있어야 한다)",
  commands: [list, show, exportCommand, rename, speaker, remove],
};
