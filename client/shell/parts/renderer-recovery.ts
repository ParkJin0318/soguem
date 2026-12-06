import type { BrowserWindow } from "electron";

const CRASH_SPAN_MS = 60_000;
const MAX_RELOADS = 3;

export function reloadWhenRendererGone(window: BrowserWindow, label: string): void {
  const reloads: number[] = [];
  window.webContents.on("render-process-gone", (_event, details) => {
    if (details.reason === "clean-exit" || window.isDestroyed()) return;
    const now = Date.now();
    while (reloads.length > 0 && now - reloads[0]! > CRASH_SPAN_MS) reloads.shift();
    if (reloads.length >= MAX_RELOADS) {
      console.error(`${label} 화면이 ${CRASH_SPAN_MS / 1000}초 안에 ${MAX_RELOADS}번 넘게 내려가 다시 싣지 않습니다(${details.reason}, ${details.exitCode})`);
      return;
    }
    reloads.push(now);
    console.error(`${label} 화면의 렌더러가 내려가 다시 싣습니다(${details.reason}, ${details.exitCode})`);
    window.webContents.reload();
  });
}
