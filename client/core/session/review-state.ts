import { createContext, useContext, useSyncExternalStore } from "react";
import { PanelState, perSession } from "./panels.tsx";

export interface ReviewSnapshot {
  open: boolean;
  tab: "changes" | "file";
  selectedPath?: string;
  filePath?: string;
  fileLine?: number;
  fileLineEnd?: number;
  openFiles?: string[];
  showTree?: boolean;
  fileNonce?: number;
  layout?: "unified" | "split";
}

class ReviewState extends PanelState<ReviewSnapshot> {
  constructor(sessionID: string) {
    super(sessionID, "review", { open: false, tab: "changes" });
  }

  openFile(path: string, line?: number, lineEnd?: number): void {
    const openFiles = (this.snapshot.openFiles ?? []).includes(path) ? this.snapshot.openFiles : [...(this.snapshot.openFiles ?? []), path];
    this.snapshot = { ...this.snapshot, fileLine: undefined, fileLineEnd: undefined };
    this.set({
      open: true, tab: "file", filePath: path, showTree: false, ...(openFiles !== undefined ? { openFiles } : {}),
      ...(line !== undefined ? { fileLine: line } : {}), ...(lineEnd !== undefined && line !== undefined && lineEnd > line ? { fileLineEnd: lineEnd } : {}),
      fileNonce: (this.snapshot.fileNonce ?? 0) + 1,
    });
  }

  closeFile(path: string): void {
    const openFiles = (this.snapshot.openFiles ?? []).filter((candidate) => candidate !== path);
    if (this.snapshot.filePath !== path) {
      this.set({ openFiles });
      return;
    }
    const next = openFiles.at(-1);
    this.snapshot = { ...this.snapshot, filePath: undefined, fileLine: undefined, fileLineEnd: undefined };
    this.set({ openFiles, ...(next !== undefined ? { filePath: next } : { showTree: true }) });
  }
}

export const reviewState = perSession((sessionID) => new ReviewState(sessionID));

export function useReviewState(sessionID: string): ReviewSnapshot {
  const state = reviewState(sessionID);
  return useSyncExternalStore(state.subscribe, state.get);
}

export const FileOpenerContext = createContext<((path: string, line?: number, lineEnd?: number) => void) | undefined>(undefined);

export function useFileOpener(): ((path: string, line?: number, lineEnd?: number) => void) | undefined {
  return useContext(FileOpenerContext);
}
