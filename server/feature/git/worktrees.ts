import { normalize } from "node:path";

export interface WorktreeEntry {
  path: string;
  head: string;
  branch?: string;
  main: boolean;
  locked: boolean;
  prunable: boolean;
  bare: boolean;
}

export function parseWorktrees(output: string): WorktreeEntry[] {
  if (output.trim() === "") return [];
  return output.replace(/\0+$/, "").split("\0\0").map((block, index) => {
    const entry: WorktreeEntry = { path: "", head: "", main: index === 0, locked: false, prunable: false, bare: false };
    for (const field of block.split("\0")) {
      if (field.startsWith("worktree ")) entry.path = normalize(field.slice("worktree ".length));
      else if (field.startsWith("HEAD ")) entry.head = field.slice("HEAD ".length);
      else if (field.startsWith("branch ")) entry.branch = field.slice("branch ".length).replace(/^refs\/heads\//, "");
      else if (field === "locked" || field.startsWith("locked ")) entry.locked = true;
      else if (field === "prunable" || field.startsWith("prunable ")) entry.prunable = true;
      else if (field === "bare") entry.bare = true;
    }
    return entry;
  }).filter((entry) => entry.path !== "");
}

const INVALID_REF = /[\x00-\x20\x7F~^:?*[\\|"<>]+|@\{|\.\.+|^\.|\.$|\.lock$|\/$/g;

export function sanitizedRefName(name: string): string {
  return name.replace(INVALID_REF, "-").replace(/^[-+]*/g, "");
}

export function validFolderName(name: string): boolean {
  return name !== "" && name !== "." && name !== ".." && !name.includes("/") && !name.includes("\0");
}
