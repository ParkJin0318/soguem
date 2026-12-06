import { app, dialog, ipcMain, shell, type BrowserWindow, type OpenDialogOptions } from "electron";
import { readFileSync, writeFileSync } from "node:fs";
import { SHELL_CHANNELS } from "../../../shared/shell/contract.ts";

export function registerFileServices(window: () => BrowserWindow | null): void {
  const choose = async (properties: OpenDialogOptions["properties"], initial?: string): Promise<string | null> => {
    const options: OpenDialogOptions = { properties, ...(initial ? { defaultPath: initial } : {}) };
    const parent = window();
    const result = parent ? await dialog.showOpenDialog(parent, options) : await dialog.showOpenDialog(options);
    return result.canceled ? null : (result.filePaths[0] ?? null);
  };
  ipcMain.handle(SHELL_CHANNELS.openPath, (_event, path: string) => shell.openPath(path));
  ipcMain.on(SHELL_CHANNELS.revealPath, (_event, path: string) => shell.showItemInFolder(path));
  ipcMain.handle(SHELL_CHANNELS.chooseDirectory, (_event, initial?: string) => choose(["openDirectory", "createDirectory"], initial));
  ipcMain.handle(SHELL_CHANNELS.chooseFile, (_event, initial?: string) => choose(["openFile"], initial));
}

export function openLinksExternally(window: BrowserWindow): void {
  window.webContents.setWindowOpenHandler(({ url }) => {
    if (/^(https?|mailto):/.test(url)) void shell.openExternal(url);
    return { action: "deny" };
  });
  window.webContents.on("will-navigate", (event, url) => {
    if (url === window.webContents.getURL()) return;
    event.preventDefault();
    if (/^https?:/.test(url)) void shell.openExternal(url);
  });
}

export interface UISource {
  devURL?: string | undefined;
  indexFile: string;
}

export function loadUI(target: BrowserWindow, source: UISource, route?: string): void {
  if (source.devURL) void target.loadURL(route ? `${source.devURL}#/${route}` : source.devURL);
  else void target.loadFile(source.indexFile, route ? { hash: `/${route}` } : {});
}

export interface CaptureOptions {
  path: string;
  hash?: string | undefined;
  script?: string | undefined;
  scriptDelayMs: number;
  delayMs: number;
}

export function captureForInspection(target: BrowserWindow, options: CaptureOptions | undefined): void {
  if (!options) return;
  target.webContents.once("did-finish-load", () => {
    if (options.hash) void target.webContents.executeJavaScript(`location.hash = ${JSON.stringify(options.hash)}`);
    const { script } = options;
    if (script) {
      setTimeout(() => {
        void target.webContents.executeJavaScript(readFileSync(script, "utf8"), true).catch((error) => console.error(error));
      }, options.scriptDelayMs);
    }
    setTimeout(async () => {
      const image = await target.webContents.capturePage();
      writeFileSync(options.path, image.toPNG());
      app.quit();
    }, options.delayMs);
  });
}
