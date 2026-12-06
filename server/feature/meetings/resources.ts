import { join } from "node:path";

export function resourcesDirectory(): string {
  return process.env.MEETING_RESOURCES || join(import.meta.dir, "resources");
}
