import { cp, mkdir, rename, rm, stat } from "node:fs/promises";
import { homedir } from "node:os";
import { basename, extname, join } from "node:path";

export type MoveToTrash = (path: string) => Promise<void>;

export function trashMover(home: string = homedir()): MoveToTrash {
  return async (path) => {
    const trash = join(home, ".Trash");
    await mkdir(trash, { recursive: true });
    const target = await freeName(trash, basename(path));
    try {
      await rename(path, target);
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "EXDEV") throw error;
      await cp(path, target, { recursive: true });
      await rm(path, { recursive: true, force: true });
    }
  };
}

async function freeName(directory: string, name: string): Promise<string> {
  const first = join(directory, name);
  if (!(await exists(first))) return first;
  const extension = extname(name);
  const stem = name.slice(0, name.length - extension.length);
  const stamp = new Date().toISOString().replace(/[-:]/g, "").replace(/\..+$/, "");
  for (let index = 0; ; index += 1) {
    const candidate = join(directory, `${stem} ${stamp}${index === 0 ? "" : ` ${index}`}${extension}`);
    if (!(await exists(candidate))) return candidate;
  }
}

async function exists(path: string): Promise<boolean> {
  try {
    await stat(path);
    return true;
  } catch {
    return false;
  }
}
