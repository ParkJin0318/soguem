import { watch as fsWatch } from "node:fs";
import { errorMessage } from "../../../shared/strings.ts";

const IGNORED_DIRECTORIES = new Set([
  ".git", ".wikimap", ".obsidian", ".claude", ".github", ".trash", ".cache", "node_modules", "__pycache__", ".venv", "venv", "graphify-out",
]);
const IGNORED_FILES = new Set(["MAP.md", ".DS_Store"]);

export const VAULT_INDEX_QUIET_MS = 30_000;

export function touchesVaultIndex(relative: string | null | undefined): boolean {
  if (relative === null || relative === undefined || relative === "") return false;
  const segments = relative.split("/");
  if (segments.some((segment) => IGNORED_DIRECTORIES.has(segment))) return false;
  return !IGNORED_FILES.has(segments.at(-1) ?? "");
}

export interface VaultWatchHandle {
  close(): void;
}

export interface VaultIndexWatcherOptions {
  onQuiet: (root: string) => void | Promise<void>;
  quietMs?: number;
  watch?: (root: string, onChange: (relative: string | null) => void) => VaultWatchHandle;
}

export class VaultIndexWatcher {
  private root: string | undefined;
  private handle: VaultWatchHandle | undefined;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private readonly quietMs: number;
  private readonly watchVault: (root: string, onChange: (relative: string | null) => void) => VaultWatchHandle;

  constructor(private readonly options: VaultIndexWatcherOptions) {
    this.quietMs = options.quietMs ?? VAULT_INDEX_QUIET_MS;
    this.watchVault = options.watch ?? defaultWatch;
  }

  start(root: string): void {
    if (this.root === root && this.handle !== undefined) return;
    this.stop();
    try {
      this.handle = this.watchVault(root, (relative) => {
        if (touchesVaultIndex(relative)) this.schedule();
      });
      this.root = root;
    } catch {
      this.handle = undefined;
    }
  }

  stop(): void {
    this.handle?.close();
    this.handle = undefined;
    this.root = undefined;
    if (this.timer !== undefined) clearTimeout(this.timer);
    this.timer = undefined;
  }

  private schedule(): void {
    if (this.timer !== undefined) clearTimeout(this.timer);
    this.timer = setTimeout(() => {
      this.timer = undefined;
      void this.run();
    }, this.quietMs);
    this.timer.unref?.();
  }

  private async run(): Promise<void> {
    const root = this.root;
    if (root === undefined) return;
    try {
      await this.options.onQuiet(root);
    } catch (error) {
      console.error(`[wiki] vault 변경을 반영하지 못했습니다: ${errorMessage(error)}`);
    }
  }
}

function defaultWatch(root: string, onChange: (relative: string | null) => void): VaultWatchHandle {
  const watcher = fsWatch(root, { recursive: true }, (_event, name) => onChange(name === null ? null : String(name)));
  watcher.on("error", () => watcher.close());
  return watcher;
}
