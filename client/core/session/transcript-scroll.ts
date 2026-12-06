import type { VirtualItem } from "@tanstack/react-virtual";

export const BOTTOM_SLACK = 80;

const MEMORY_LIMIT = 32;

export interface ScrollBox {
  top: number;
  height: number;
  viewport: number;
}

export function followsBottom(following: boolean, previousTop: number, box: ScrollBox): boolean {
  if (box.height - box.top - box.viewport <= BOTTOM_SLACK) return true;
  return box.top < previousTop ? false : following;
}

export interface TranscriptScroll {
  pinned: boolean;
  top: number;
  anchor?: { key: string; offset: number };
  measured: VirtualItem[];
}

const memory = new Map<string, TranscriptScroll>();

export function rememberScroll(key: string, scroll: TranscriptScroll): void {
  memory.delete(key);
  memory.set(key, scroll);
  for (const oldest of memory.keys()) {
    if (memory.size <= MEMORY_LIMIT) break;
    memory.delete(oldest);
  }
}

export function recallScroll(key: string): TranscriptScroll | undefined {
  return memory.get(key);
}

export function restoredTop(
  scroll: TranscriptScroll, count: number, keyAt: (index: number) => string, estimateAt: (index: number) => number, margin: number,
): number {
  const anchor = scroll.anchor;
  if (anchor === undefined) return scroll.top;
  const measured = new Map(scroll.measured.map((item) => [item.key, item.size]));
  let start = margin;
  for (let index = 0; index < count; index += 1) {
    const key = keyAt(index);
    const size = measured.get(key) ?? estimateAt(index);
    if (key === anchor.key) return Math.max(0, start + Math.min(anchor.offset, size));
    start += size;
  }
  return scroll.top;
}
