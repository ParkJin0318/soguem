import type { AttachedFile } from "../../../shared/session/attachments.ts";
import { t } from "../../../shared/i18n.ts";
import { fittedImageSize, previewURL, type LocalImage } from "./local.ts";

export const IMAGE_LIMIT = 20;
const IMAGE_MAX_BYTES = 30 * 1024 * 1024;
const IMAGE_MAX_EDGE = 2000;
const IMAGE_TARGET_BYTES = 500_000;
const IMAGE_TYPES: ReadonlySet<string> = new Set(["image/png", "image/jpeg", "image/gif", "image/webp"]);

export interface IncomingFile {
  file: File;
  directory: boolean;
}

export interface SortedAttachments {
  images: File[];
  files: AttachedFile[];
  failures: string[];
}

export function incomingFiles(transfer: DataTransfer): IncomingFile[] {
  const items = [...transfer.items].filter((item) => item.kind === "file");
  if (items.length === 0) return [...transfer.files].map((file) => ({ file, directory: false }));
  return items.flatMap((item) => {
    const file = item.getAsFile();
    if (file === null) return [];
    return [{ file, directory: item.webkitGetAsEntry?.()?.isDirectory === true }];
  });
}

export function sortIncoming(incoming: readonly IncomingFile[], pathFor: (file: File) => string): SortedAttachments {
  const sorted: SortedAttachments = { images: [], files: [], failures: [] };
  for (const { file, directory } of incoming) {
    const path = pathFor(file);
    const byPath = (failure: string) => {
      if (path !== "") sorted.files.push({ path, directory });
      else sorted.failures.push(failure);
    };
    if (directory) {
      byPath(t("Couldn't read the folder's path · {name}", { name: file.name }));
    } else if (IMAGE_TYPES.has(file.type) && file.size <= IMAGE_MAX_BYTES) {
      sorted.images.push(file);
    } else if (file.type.startsWith("image/")) {
      byPath(file.size > IMAGE_MAX_BYTES
        ? t("Images over 30MB can't be attached · {name}", { name: file.name })
        : t("Only PNG, JPEG, GIF and WebP images can be attached · {name}", { name: file.name }));
    } else {
      byPath(t("Files without a path on disk can't be attached. Drag them in from Finder · {name}", { name: file.name }));
    }
  }
  return sorted;
}

export async function preparedImage(file: File): Promise<LocalImage> {
  const original = new Uint8Array(await file.arrayBuffer());
  const mediaType = file.type === "" ? "image/png" : file.type;
  const shrunk = await shrunkImage(file).catch(() => undefined);
  const data = shrunk?.data ?? original;
  const type = shrunk?.mediaType ?? mediaType;
  return { id: crypto.randomUUID(), mediaType: type, data, previewURL: previewURL(data, type) };
}

async function shrunkImage(file: File): Promise<{ data: Uint8Array; mediaType: string } | undefined> {
  if (typeof createImageBitmap !== "function" || typeof OffscreenCanvas === "undefined") return undefined;
  const bitmap = await createImageBitmap(file);
  try {
    const natural = { width: bitmap.width, height: bitmap.height };
    let size = fittedImageSize(natural, { width: IMAGE_MAX_EDGE, height: IMAGE_MAX_EDGE });
    if (file.size <= IMAGE_TARGET_BYTES && size.width === natural.width && size.height === natural.height) return undefined;
    for (let attempt = 0; attempt < 5; attempt += 1) {
      const canvas = new OffscreenCanvas(size.width, size.height);
      canvas.getContext("2d")?.drawImage(bitmap, 0, 0, size.width, size.height);
      for (const quality of [0.9, 0.8, 0.7]) {
        const blob = await canvas.convertToBlob({ type: "image/webp", quality });
        if (blob.size <= IMAGE_TARGET_BYTES) return { data: new Uint8Array(await blob.arrayBuffer()), mediaType: blob.type === "" ? "image/webp" : blob.type };
      }
      size = fittedImageSize(size, { width: size.width * 0.75, height: size.height * 0.75 });
    }
    return undefined;
  } finally {
    bitmap.close();
  }
}
