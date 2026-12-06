import { homedir } from "node:os";
import { tildeExpanded } from "../../../shared/strings.ts";

export function expandTilde(path: string): string {
  return tildeExpanded(path, homedir());
}
