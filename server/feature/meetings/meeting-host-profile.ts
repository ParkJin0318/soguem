export interface MeetingPaths {
  readonly supportDirectory: string;
  readonly recordings: string;
  readonly models: string;
  readonly diarization: string;
}

export interface MeetingHostProfile {
  readonly appSupportName: string;
  readonly displayName: string;
  readonly paths: MeetingPaths;
}
