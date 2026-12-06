import { basename, dirname, join } from "node:path";

export function deletingPathExtension(path: string): string {
  const name = basename(path);
  const dot = name.lastIndexOf(".");
  if (dot <= 0) return path;
  return join(dirname(path), name.slice(0, dot));
}

export function appendingPathExtension(path: string, extension: string): string {
  return `${path}.${extension}`;
}
