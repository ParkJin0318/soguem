import { closeSync, openSync, readFileSync, unlinkSync, writeSync } from "node:fs";
import { processAlive } from "../core/data/process-alive.ts";

export interface Lock {
  release(): void;
}

export function acquireLock(path: string): Lock | null {
  for (let attempt = 0; attempt < 2; attempt++) {
    try {
      const fd = openSync(path, "wx");
      writeSync(fd, String(process.pid));
      closeSync(fd);
      return {
        release() {
          try {
            if (readFileSync(path, "utf8") === String(process.pid)) unlinkSync(path);
          } catch {
          }
        },
      };
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "EEXIST") throw error;
      let holder = Number.NaN;
      try {
        holder = Number(readFileSync(path, "utf8").trim());
      } catch {
        continue;
      }
      if (processAlive(holder)) return null;
      try {
        unlinkSync(path);
      } catch {
      }
    }
  }
  return null;
}
