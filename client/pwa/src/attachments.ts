import { previewURL, type LocalImage } from "../../core/session/local.ts";
import { t } from "../../../shared/i18n.ts";

const LONG_SIDE = 2000;
const TARGET_BYTES = 500_000;
const KEPT_TYPES: ReadonlySet<string> = new Set(["image/png", "image/jpeg", "image/gif", "image/webp"]);

function toJPEG(canvas: HTMLCanvasElement, quality: number): Promise<Blob> {
  return new Promise((resolve, reject) => {
    canvas.toBlob((blob) => (blob === null ? reject(new Error(t("Couldn't shrink the image."))) : resolve(blob)), "image/jpeg", quality);
  });
}

async function shrink(file: File): Promise<Blob> {
  if (file.type === "image/gif" && file.size <= TARGET_BYTES) return file;
  const bitmap = await createImageBitmap(file);
  try {
    let scale = Math.min(1, LONG_SIDE / Math.max(bitmap.width, bitmap.height));
    if (KEPT_TYPES.has(file.type) && scale === 1 && file.size <= TARGET_BYTES) return file;
    const canvas = document.createElement("canvas");
    const context = canvas.getContext("2d");
    if (context === null) throw new Error(t("Couldn't shrink the image."));
    let last: Blob | undefined;
    for (let attempt = 0; attempt < 5; attempt += 1) {
      canvas.width = Math.max(1, Math.round(bitmap.width * scale));
      canvas.height = Math.max(1, Math.round(bitmap.height * scale));
      context.fillStyle = "#ffffff";
      context.fillRect(0, 0, canvas.width, canvas.height);
      context.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
      for (const quality of [0.85, 0.75, 0.65]) {
        last = await toJPEG(canvas, quality);
        if (last.size <= TARGET_BYTES) return last;
      }
      scale *= 0.75;
    }
    return last ?? file;
  } finally {
    bitmap.close();
  }
}

export async function prepareImage(file: File): Promise<LocalImage> {
  const blob = await shrink(file);
  const data = new Uint8Array(await blob.arrayBuffer());
  const mediaType = blob.type === "" ? "image/jpeg" : blob.type;
  return { id: crypto.randomUUID(), mediaType, data, previewURL: previewURL(data, mediaType) };
}
