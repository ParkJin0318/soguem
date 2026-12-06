export type DesktopReadiness = "ready" | "missing" | "denied" | "failed";

export interface DesktopStatusValue {
  state: DesktopReadiness;
  title?: string;
  detail?: string;
  version?: string;
}

export interface DesktopAppView {
  key: string;
  name: string;
  detail?: string;
  policy: string;
  running: boolean;
}

export interface DesktopActivityView {
  id: string;
  at: string;
  label: string;
  app?: string;
  tone: "neutral" | "error";
  detail?: string;
}

export interface DesktopSessionValue {
  apps: DesktopAppView[];
  activity: DesktopActivityView[];
  cursor: boolean;
}

export interface DesktopAppChoice {
  name: string;
  attached: boolean;
}

export const DESKTOP_STATUS_TOPIC = "desktop.status";
export const desktopSessionTopic = (sessionID: string): string => `desktop.session:${sessionID}`;
export const desktopOpenTopic = (sessionID: string): string => `desktop.open:${sessionID}`;

export const EMPTY_DESKTOP_SESSION: DesktopSessionValue = { apps: [], activity: [], cursor: true };

export interface DesktopIntents {
  "desktop.refresh": { args: Record<string, never>; reply: DesktopStatusValue };
  "desktop.apps": { args: { id: string }; reply: DesktopAppChoice[] };
  "desktop.attach": { args: { id: string; app: string }; reply: DesktopSessionValue };
  "desktop.detach": { args: { id: string; app: string }; reply: null };
  "desktop.cursor": { args: { id: string; on: boolean }; reply: null };
}
