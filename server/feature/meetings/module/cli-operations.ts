import { z } from "zod";
import type { MeetingDeleteReply } from "../../../../shared/protocol/meetings.ts";
import { APP_MEETING_PARTS, APP_OPERATIONS } from "../../../../tools/src/app/protocol.ts";
import { pickByID } from "../../../core/host/cli-lookup.ts";
import type { MeetingCenter } from "../meeting-center.ts";
import { speakerLabels, type Meeting } from "../meeting.ts";
import { idArgs, parseArgs } from "./args.ts";
import { appMeeting, appMeetingDocument, appMeetingExport } from "./presentation.ts";
import { rankedMeetings, type MeetingRank } from "./search.ts";

export interface MeetingCliHost {
  register(name: string, handler: (args: unknown) => unknown): void;
  center(): MeetingCenter | undefined;
  rank: MeetingRank;
  act(run: (center: MeetingCenter) => Promise<void>): Promise<void>;
  deleteMeeting(id: string): Promise<MeetingDeleteReply>;
}

export function registerMeetingCliOperations(host: MeetingCliHost): void {
  const cli = <A, R>(name: string, schema: z.ZodType<A>, handler: (args: A) => R): void => {
    host.register(name, (args) => handler(parseArgs(name, schema, args)));
  };
  const center = (): MeetingCenter => {
    const value = host.center();
    if (value === undefined) throw new Error("앱이 아직 준비 중입니다. 잠시 뒤 다시 실행해 주십시오.");
    return value;
  };
  const find = async (id: string): Promise<Meeting> => pickByID(await center().meetings(), id, (meeting) => meeting.id, "미팅");

  cli(APP_OPERATIONS.meetingList, z.object({ query: z.string().optional(), limit: z.number().int().positive().optional() }),
    async ({ query, limit }) => {
      const meetings = await center().meetings();
      const matched = query === undefined || query.trim() === ""
        ? meetings : (await rankedMeetings(meetings, query, limit ?? meetings.length, host.rank)).map(({ meeting }) => meeting);
      return matched.slice(0, limit ?? matched.length).map(appMeeting);
    });
  cli(APP_OPERATIONS.meetingShow, z.object({ id: z.string(), part: z.enum(APP_MEETING_PARTS).optional() }),
    async ({ id, part }) => {
      const meeting = await find(id);
      return appMeetingDocument(meeting, part ?? "summary");
    });
  cli(APP_OPERATIONS.meetingExport, idArgs, async ({ id }) => appMeetingExport(await find(id)));
  cli(APP_OPERATIONS.meetingRename, z.object({ id: z.string(), title: z.string() }), async ({ id, title }) => {
    const meeting = await find(id);
    if (title.trim() === "") throw new Error("제목을 입력해 주십시오.");
    await host.act((value) => value.renameMeeting(meeting.id, title));
    return appMeeting(await find(meeting.id));
  });
  cli(APP_OPERATIONS.meetingRenameSpeaker, z.object({ id: z.string(), label: z.string(), name: z.string() }),
    async ({ id, label, name }) => {
      const meeting = await find(id);
      const labels = speakerLabels(meeting);
      if (!labels.includes(label)) {
        throw new Error(`없는 화자 라벨입니다: ${label}${labels.length === 0 ? "" : ` (있는 라벨: ${labels.join(", ")})`}`);
      }
      await host.act((value) => value.renameSpeaker(meeting.id, label, name));
      const updated = await find(meeting.id);
      return appMeetingDocument(updated, "transcript");
    });
  cli(APP_OPERATIONS.meetingDelete, idArgs, async ({ id }) => {
    const meeting = await find(id);
    const { deleted } = await host.deleteMeeting(meeting.id);
    if (!deleted) throw new Error("녹음 중인 미팅은 지울 수 없습니다.");
    return appMeeting(meeting);
  });
}
