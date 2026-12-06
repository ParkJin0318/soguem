import { chmodSync, existsSync, mkdirSync, readFileSync, watch, writeFileSync, type FSWatcher } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { isLocalURL } from "../../../shared/session/preview.ts";

export interface BrowserShimInit {
  openPreview: (sessionID: string, url: string) => boolean;
  openExternal: (url: string) => void;
  root?: string;
}

export class BrowserShim {
  private readonly root: string;
  private readonly inbox: string;
  private readonly script: string;
  private watcher: FSWatcher | undefined;
  private readonly offsets = new Map<string, number>();

  constructor(private readonly init: BrowserShimInit) {
    this.root = init.root ?? join(tmpdir(), `soguem-preview-${process.pid}`);
    this.inbox = join(this.root, "inbox");
    this.script = join(this.root, "browser");
  }

  environment(sessionID: string): Record<string, string> {
    this.ensure();
    return { BROWSER: this.script, SOGUEM_PREVIEW_INBOX: join(this.inbox, sessionID) };
  }

  close(): void {
    this.watcher?.close();
    this.watcher = undefined;
  }

  private drain(sessionID: string): void {
    const path = join(this.inbox, sessionID);
    let text: string;
    try {
      text = readFileSync(path, "utf8");
    } catch {
      return;
    }
    const start = this.offsets.get(path) ?? 0;
    if (text.length <= start) return;
    this.offsets.set(path, text.length);
    for (const line of text.slice(start).split("\n")) {
      const url = line.trim();
      if (url === "") continue;
      if (isLocalURL(url) && this.init.openPreview(sessionID, url)) continue;
      if (/^https?:\/\//.test(url)) this.init.openExternal(url);
    }
  }

  private ensure(): void {
    if (this.watcher !== undefined && existsSync(this.script)) return;
    mkdirSync(this.inbox, { recursive: true });
    writeFileSync(this.script, [
      "#!/bin/sh",
      "for url in \"$@\"; do",
      "  if [ -n \"$SOGUEM_PREVIEW_INBOX\" ]; then printf '%s\\n' \"$url\" >> \"$SOGUEM_PREVIEW_INBOX\"; else /usr/bin/open \"$url\"; fi",
      "done",
      "",
    ].join("\n"));
    chmodSync(this.script, 0o755);
    this.watcher?.close();
    try {
      this.watcher = watch(this.inbox, (_event, name) => {
        if (typeof name === "string" && name !== "") this.drain(name);
      });
    } catch {
      this.watcher = undefined;
    }
  }
}
