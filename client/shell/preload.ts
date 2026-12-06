import { shellBridge } from "./parts/preload.ts";
import { contextBridge, ipcRenderer } from "electron";

contextBridge.exposeInMainWorld("soguemShell", {
  ...shellBridge(ipcRenderer),
  coreEndpoint: () => ipcRenderer.invoke("core-endpoint"),
  onCoreUp: (listener: (endpoint: { port: number; token: string }) => void) => {
    ipcRenderer.on("core-up", (_event, endpoint) => listener(endpoint));
  },
  notify: (payload: { id: string; title: string; body: string; group?: string }) => ipcRenderer.send("notify", payload),
  closeNotifications: (group: string) => ipcRenderer.send("notify-close", group),
  onNotificationClicked: (listener: (id: string) => void) => {
    ipcRenderer.on("notification-clicked", (_event, id) => listener(id));
  },
  openSection: (hash: string) => ipcRenderer.send("open-section", hash),
  setDockBadge: (text: string) => ipcRenderer.send("dock-badge", text),
  setThemeMode: (mode: "system" | "light" | "dark") => ipcRenderer.send("theme-mode", mode),
  quitApp: () => ipcRenderer.send("quit-app"),
  onCoreDown: (listener: (info: { code: number | null; restarting: boolean }) => void) => {
    ipcRenderer.on("core-down", (_event, info) => listener(info));
  },
});
