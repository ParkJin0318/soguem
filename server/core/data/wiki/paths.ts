import { lstatSync, readlinkSync } from "node:fs";
import { dirname } from "node:path";

const FNV_OFFSET = 0xcbf29ce484222325n;
const FNV_PRIME = 0x100000001b3n;
const U64_MASK = 0xffffffffffffffffn;

export function stableKey(text: string): string {
  let hash = FNV_OFFSET;
  for (const byte of new TextEncoder().encode(text)) {
    hash ^= BigInt(byte);
    hash = (hash * FNV_PRIME) & U64_MASK;
  }
  return hash.toString(16).padStart(16, "0");
}

const MAX_SYMLINK_DEPTH = 40;

export function resolveSymlinks(path: string, depth = 0): string | null {
  if (depth > MAX_SYMLINK_DEPTH) return null;
  const absolute = path.startsWith("/") ? path : `${process.cwd()}/${path}`;
  let current = "/";
  for (const component of absolute.split("/")) {
    if (component === "" || component === ".") continue;
    if (component === "..") {
      current = dirname(current);
      continue;
    }
    const candidate = current === "/" ? `/${component}` : `${current}/${component}`;
    let isLink = false;
    try {
      isLink = lstatSync(candidate).isSymbolicLink();
    } catch {
    }
    if (!isLink) {
      current = candidate;
      continue;
    }
    let link: string;
    try {
      link = readlinkSync(candidate);
    } catch {
      return null;
    }
    const resolved = resolveSymlinks(link.startsWith("/") ? link : `${current}/${link}`, depth + 1);
    if (resolved === null) return null;
    current = resolved;
  }
  return current;
}
