import { folderKey } from "../protocol/server.ts";

export const SHELL_CHANNELS = {
  openPath: "open-path",
  revealPath: "reveal-path",
  chooseDirectory: "choose-directory",
  chooseFile: "choose-file",
  widgetVisible: "widget-visible",
  windowFront: "window-front",
} as const;

export const SHELL_DATA_FOLDER = "soguem-shell";

export function shellDataFolder(home: string, liveHome: string): string {
  return home === liveHome ? SHELL_DATA_FOLDER : `${SHELL_DATA_FOLDER}.${folderKey(home)}`;
}

export const WIDGET_ROUTE = "widget";

export const WIDGET_METRICS = {
  width: 380,
  height: 130,
  inset: 20,
  edge: 24,
} as const;

export interface ShellBridge {
  openPath(path: string): Promise<string>;
  revealPath(path: string): void;
  chooseDirectory(initial?: string): Promise<string | null>;
  chooseFile(initial?: string): Promise<string | null>;
  setWidgetVisible(visible: boolean): void;
  pathForFile?(file: File): string;
  onWindowFront?(listener: (front: boolean) => void): () => void;
}

export interface DaemonEndpoint {
  port: number;
  token: string;
}
