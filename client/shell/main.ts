import { SERVER_APP, SERVER_BUILD_STAMP, parseBuildStamp, serverAppExecutable } from "../../shared/protocol/server.ts";
import { SHELL_CHANNELS, shellDataFolder } from "../../shared/shell/contract.ts";
import { ServerConnection, type ServerLaunch } from "./parts/server-connection.ts";
import { reloadWhenRendererGone } from "./parts/renderer-recovery.ts";
import { captureForInspection, loadUI, openLinksExternally, registerFileServices, type UISource } from "./parts/services.ts";
import { WidgetPanel } from "./parts/widget-panel.ts";
import { app, BrowserWindow, ipcMain, nativeTheme, Notification } from "electron";
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";

const appRoot = app.getAppPath();
const repoRoot = join(appRoot, "..", "..");
let window: BrowserWindow | null = null;
let relaunchRequested = false;

const bundle = (() => {
  const root = process.resourcesPath ?? "";
  return existsSync(join(root, "server", "main.js")) ? root : null;
})();

const preloadPath = join(appRoot, "dist", "preload.cjs");
const ui: UISource = {
  devURL: process.env.SOGUEM_UI_URL,
  indexFile: bundle ? join(bundle, "ui", "index.html") : join(repoRoot, "client", "app", "dist", "index.html"),
};

app.commandLine.appendSwitch("disable-blink-features", "CompositeClipPathAnimation");

function appBundle(): string {
  let path = app.getPath("exe");
  while (path !== "/" && !path.endsWith(".app")) path = dirname(path);
  return path;
}

function bundleBuild(main: string): string {
  try {
    const stamped = parseBuildStamp(readFileSync(join(dirname(main), SERVER_BUILD_STAMP), "utf8"));
    if (stamped !== undefined) return stamped;
  } catch {
  }
  return createHash("sha256").update(readFileSync(main)).digest("hex").slice(0, 12);
}

const appData = app.getPath("appData");
const liveHome = join(appData, "soguem");

function serverLaunch(): ServerLaunch {
  if (bundle) {
    const main = join(bundle, "server", "main.js");
    return {
      home: existsSync(join(bundle, "live")) ? liveHome : join(appData, "soguem-ts"),
      ensure: { command: serverAppExecutable(join(bundle, "bin", SERVER_APP.bundle)), args: [main, "service", "ensure", "--from-bundle", bundle] },
      helper: join(bundle, "bin", "meeting-audio"),
      bundle: appBundle(),
      fresh: false,
      bundleBuild: bundleBuild(main),
    };
  }
  return {
    home: process.env.SOGUEM_HOME || join(appData, "soguem-ts"),
    ensure: { command: process.env.SOGUEM_BUN ?? "bun", args: ["run", join(repoRoot, "server", "app", "main.ts"), "service", "ensure", "--from-repo", repoRoot] },
    helper: join(repoRoot, "client", "native", ".build", "release", "meeting-audio"),
    bundle: appBundle(),
    fresh: true,
    bundleBuild: undefined,
  };
}

const launch = serverLaunch();
app.setPath("userData", join(appData, shellDataFolder(launch.home, liveHome)));

const daemon = new ServerConnection({
  launch,
  onUp: (endpoint) => {
    window?.webContents.send("core-up", endpoint);
    widget.send("core-up", endpoint);
  },
  onDown: (info) => window?.webContents.send("core-down", info),
});

const widget = new WidgetPanel({ preload: preloadPath, load: (target, route) => loadUI(target, ui, route) });

function createWindow(): void {
  window = new BrowserWindow({
    width: 1280,
    height: 820,
    minWidth: 960,
    minHeight: 600,
    titleBarStyle: "hiddenInset",
    trafficLightPosition: { x: 16, y: 16 },
    show: !process.env.SOGUEM_CAPTURE,
    backgroundColor: nativeTheme.shouldUseDarkColors ? "#1b1b1b" : "#f1f1f1",
    webPreferences: {
      preload: preloadPath, contextIsolation: true, sandbox: true,
      ...(process.env.SOGUEM_CAPTURE ? { backgroundThrottling: false } : {}),
    },
  });
  openLinksExternally(window);
  reloadWhenRendererGone(window, "메인 창");
  loadUI(window, ui);
  const tellFront = (front: boolean) => window?.webContents.send(SHELL_CHANNELS.windowFront, front);
  const behind = () => tellFront(false);
  window.on("focus", () => tellFront(true));
  window.webContents.on("did-finish-load", () => tellFront(window?.isFocused() ?? false));
  window.on("blur", behind);
  window.on("minimize", behind);
  window.on("hide", behind);
  window.on("closed", () => {
    window = null;
    if (!widget.isVisible()) app.quit();
  });
  captureForInspection(window, process.env.SOGUEM_CAPTURE ? {
    path: process.env.SOGUEM_CAPTURE,
    hash: process.env.SOGUEM_CAPTURE_HASH,
    script: process.env.SOGUEM_CAPTURE_SCRIPT,
    scriptDelayMs: 2500,
    delayMs: Number(process.env.SOGUEM_CAPTURE_DELAY ?? 2500),
  } : undefined);
}

function registerShellServices(): void {
  registerFileServices(() => window);
  const grouped = new Map<string, Notification>();
  const closeGroup = (group: string) => {
    grouped.get(group)?.close();
    grouped.delete(group);
  };
  ipcMain.on("notify-close", (_event, group: string) => closeGroup(group));
  ipcMain.on("notify", (_event, payload: { id: string; title: string; body: string; group?: string }) => {
    if (!Notification.isSupported()) return;
    const notification = new Notification({ title: payload.title, body: payload.body, silent: false });
    const group = payload.group;
    if (group !== undefined) {
      closeGroup(group);
      grouped.set(group, notification);
      notification.on("close", () => { if (grouped.get(group) === notification) grouped.delete(group); });
    }
    notification.on("failed", (_event, error) => console.error(`알림을 띄우지 못했습니다: ${error}`));
    notification.on("click", () => {
      if (!window) createWindow();
      if (window?.isMinimized()) window.restore();
      window?.show();
      window?.focus();
      window?.webContents.send("notification-clicked", payload.id);
      if (group !== undefined && grouped.get(group) === notification) grouped.delete(group);
    });
    notification.show();
  });
  ipcMain.on("dock-badge", (_event, text: string) => app.dock?.setBadge(text));
  ipcMain.on("quit-app", () => {
    relaunchRequested = true;
    app.quit();
  });
  ipcMain.on("theme-mode", (_event, mode: string) => {
    if (mode === "system" || mode === "light" || mode === "dark") nativeTheme.themeSource = mode;
  });
  ipcMain.on("open-section", (_event, hash: string) => {
    if (!window) createWindow();
    if (window?.isMinimized()) window.restore();
    window?.show();
    window?.focus();
    void window?.webContents.executeJavaScript(`location.hash = ${JSON.stringify(hash)}`);
  });
}

if (!app.requestSingleInstanceLock()) {
  app.quit();
} else {
  app.on("second-instance", () => {
    if (!window) return;
    if (window.isMinimized()) window.restore();
    window.focus();
  });
  ipcMain.handle("core-endpoint", () => daemon.ensure());
  registerShellServices();
  app.whenReady().then(() => {
    void daemon.ensure();
    createWindow();
    if (!process.env.SOGUEM_CAPTURE) widget.open();
    app.on("activate", () => { if (!window) createWindow(); });
  });
  let quitting = false;
  app.on("before-quit", (event) => {
    if (quitting) return;
    quitting = true;
    event.preventDefault();
    void daemon.shutdown(relaunchRequested).finally(() => app.quit());
  });
  app.on("window-all-closed", () => app.quit());
}
