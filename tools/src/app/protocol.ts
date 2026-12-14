export const APP_ENDPOINT_FILE = "cli-endpoint.json";
export const SERVER_SESSION_ENV = "SOGUEM_SERVER_SESSION";

export interface AppEndpoint {
  port: number;
  token: string;
  pid: number;
}

export const APP_OPERATIONS = {
  calendarEvents: "calendar.events",
  meetingList: "meeting.list",
  meetingShow: "meeting.show",
  meetingExport: "meeting.export",
  meetingRename: "meeting.rename",
  meetingRenameSpeaker: "meeting.renameSpeaker",
  meetingDelete: "meeting.delete",
  knowledgeSearch: "knowledge.search",
  knowledgeGet: "knowledge.get",
  knowledgeStatus: "knowledge.status",
  knowledgeLinks: "knowledge.links",
  knowledgePairs: "knowledge.pairs",
  knowledgeSync: "knowledge.sync",
  knowledgeLibraryAdd: "knowledge.library.add",
  knowledgeLibraryRemove: "knowledge.library.remove",
  knowledgeLibraryList: "knowledge.library.list",
  serverSetup: "server.setup",
  packsStatus: "packs.status",
  packsLink: "packs.link",
  sessionGate: "session.gate",
  remoteStatus: "remote.status",
  remoteServe: "remote.serve",
  remotePair: "remote.pair",
  remotePairReset: "remote.pair.reset",
} as const;

export interface IDArgs {
  id: string;
}

export * from "./protocol/calendar.ts";
export * from "./protocol/meeting.ts";
export * from "./protocol/knowledge.ts";
export * from "./protocol/server.ts";
export * from "./protocol/session.ts";
export * from "./protocol/remote.ts";
