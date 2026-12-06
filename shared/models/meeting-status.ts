export const MEETING_STATUSES = ["scheduled", "recording", "transcribing", "summarizing", "done", "failed"] as const;

export type MeetingStatus = (typeof MEETING_STATUSES)[number];
