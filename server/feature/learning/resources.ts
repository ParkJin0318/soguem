import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

export type PdfAssetKind = "cmap" | "font";

const FOLDERS: Record<PdfAssetKind, string> = { cmap: "cmaps", font: "standard_fonts" };
const ASSET_NAME = /^[A-Za-z0-9][A-Za-z0-9._-]{0,80}$/;

export function pdfAssetsDirectory(): string | undefined {
  const bundled = process.env.LEARNING_RESOURCES;
  if (bundled) return join(bundled, "pdf");
  try {
    return dirname(fileURLToPath(import.meta.resolve("pdfjs-dist/package.json")));
  } catch {
    return undefined;
  }
}

export function pdfAssetFolder(kind: PdfAssetKind): string | undefined {
  const root = pdfAssetsDirectory();
  if (root === undefined) return undefined;
  const folder = join(root, FOLDERS[kind]);
  return existsSync(folder) ? `${folder}/` : undefined;
}

export function readPdfAsset(kind: PdfAssetKind, name: string): Uint8Array | undefined {
  const folder = pdfAssetFolder(kind);
  if (folder === undefined || !ASSET_NAME.test(name)) return undefined;
  const path = join(folder, name);
  return existsSync(path) ? new Uint8Array(readFileSync(path)) : undefined;
}
