export type DevicePlatform = "android" | "ios";

export type DevicePower = "booted" | "booting" | "shutdown" | "blocked";

export interface DeviceView {
  id: string;
  platform: DevicePlatform;
  name: string;
  detail?: string;
  power: DevicePower;
  reason?: string;
  physical?: true;
}

export const DEVICES_TOPIC = "devices.list";

export interface DevicesValue {
  devices: DeviceView[];
  unavailable: { platform: DevicePlatform; reason: string }[];
}

export type DeviceSessionStatus = "idle" | "booting" | "ready" | "failed";

export interface DeviceSessionValue {
  status: DeviceSessionStatus;
  device?: DeviceView;
  errorTitle?: string;
  error?: string;
  buttons: DeviceButton[];
  recording?: DeviceRecordingView;
  capturing?: boolean;
  saved?: DeviceSavedView;
}

export interface DeviceRecordingView {
  startedAt: string;
  saving: boolean;
}

export interface DeviceSavedView {
  id: string;
  tone: "success" | "warning" | "error";
  title: string;
  detail?: string;
  path?: string;
}

export const deviceSessionTopic = (sessionID: string): string => `devices.session:${sessionID}`;
export const deviceOpenTopic = (sessionID: string): string => `devices.open:${sessionID}`;

export const DEVICE_SCREEN_STREAM = "devices.screen";

export const DEVICE_BUTTONS = ["home", "back", "app-switcher", "lock", "volume-up", "volume-down"] as const;
export type DeviceButton = (typeof DEVICE_BUTTONS)[number];

export interface DeviceIntents {
  "devices.refresh": { args: Record<string, never>; reply: null };
  "devices.attach": { args: { id: string; device: string }; reply: DeviceSessionValue };
  "devices.detach": { args: { id: string }; reply: null };
  "devices.shutdown": { args: { device: string }; reply: null };
  "devices.record": { args: { id: string; action: "start" | "stop"; closing?: boolean }; reply: null };
  "devices.screenshot": { args: { id: string }; reply: null };
  "devices.dismiss": { args: { id: string; notice: string }; reply: null };
}
