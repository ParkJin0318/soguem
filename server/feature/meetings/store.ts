import { meetingSchema, type Meeting } from "./meeting.ts";
import type { MeetingStoring } from "./ports.ts";
import type { LocalStore } from "../../core/data/local-store.ts";

export const MEETING_KIND = "meeting";

export class LocalMeetingStore implements MeetingStoring {
  constructor(private readonly store: LocalStore) {}

  meeting(id: string): Meeting | undefined {
    return this.store.fetch(MEETING_KIND, id, meetingSchema) ?? undefined;
  }

  allMeetings(): Meeting[] {
    return this.store.fetchAll(MEETING_KIND, meetingSchema);
  }

  upsertMeeting(meeting: Meeting): void {
    this.store.upsert(MEETING_KIND, meeting);
  }

  mutateMeeting(id: string, apply: (meeting: Meeting) => boolean): Meeting | undefined {
    return this.store.mutate(MEETING_KIND, id, meetingSchema, apply) ?? undefined;
  }

  deleteMeeting(id: string): void {
    this.store.delete(MEETING_KIND, id);
  }

  meetingStamps(): Record<string, string> {
    return this.store.stamps(MEETING_KIND);
  }
}
