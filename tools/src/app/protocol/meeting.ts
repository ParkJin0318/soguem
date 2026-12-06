export const APP_MEETING_PARTS = ["summary", "transcript", "all"] as const;
export type AppMeetingPart = (typeof APP_MEETING_PARTS)[number];

export interface AppMeetingSpeaker {
  label: string;
  name?: string;
}

export interface AppMeeting {
  id: string;
  title: string;
  status: "scheduled" | "recording" | "transcribing" | "summarizing" | "done" | "failed";
  scheduledAt: string;
  startedAt?: string;
  endedAt?: string;
  durationSeconds?: number;
  hasSummary: boolean;
  hasTranscript: boolean;
}

export interface MeetingListArgs {
  query?: string;
  limit?: number;
}

export interface MeetingShowArgs {
  id: string;
  part?: AppMeetingPart;
}

export interface AppMeetingDocument {
  meeting: AppMeeting;
  speakers: AppMeetingSpeaker[];
  text: string;
}

export interface AppMeetingExport {
  meeting: AppMeeting;
  fileName: string;
  markdown: string;
}

export interface MeetingRenameArgs {
  id: string;
  title: string;
}

export interface MeetingRenameSpeakerArgs {
  id: string;
  label: string;
  name: string;
}
