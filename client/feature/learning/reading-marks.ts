export interface MarkSource {
  quote: string;
  note: string;
}

export interface MarkSegment {
  text: string;
  kind: "plain" | "mark" | "flash";
  note?: string;
}

interface Squeezed {
  text: string;
  offsets: number[];
}

const FLASH = -1;

function squeeze(text: string): Squeezed {
  const offsets: number[] = [];
  let out = "";
  for (let at = 0; at < text.length; at += 1) {
    const character = text[at]!;
    if (/\s/.test(character)) continue;
    out += character;
    offsets.push(at);
  }
  return { text: out, offsets };
}

function locate(squeezed: Squeezed, quote: string): [number, number] | undefined {
  const needle = quote.replace(/\s+/g, "");
  if (needle === "") return undefined;
  const at = squeezed.text.indexOf(needle);
  if (at < 0) return undefined;
  return [squeezed.offsets[at]!, squeezed.offsets[at + needle.length - 1]! + 1];
}

export function markSegments(text: string, marks: readonly MarkSource[], flash?: string): MarkSegment[] {
  if (text === "") return [];
  if (marks.length === 0 && flash === undefined) return [{ text, kind: "plain" }];
  const squeezed = squeeze(text);
  const paint = new Int32Array(text.length);
  marks.forEach((mark, index) => {
    const range = locate(squeezed, mark.quote);
    if (range === undefined) return;
    for (let at = range[0]; at < range[1]; at += 1) if (paint[at] === 0) paint[at] = index + 1;
  });
  const flashed = flash === undefined ? undefined : locate(squeezed, flash);
  if (flashed !== undefined) paint.fill(FLASH, flashed[0], flashed[1]);

  const segments: MarkSegment[] = [];
  let start = 0;
  for (let at = 1; at <= text.length; at += 1) {
    if (at < text.length && paint[at] === paint[start]) continue;
    const owner = paint[start]!;
    const piece = text.slice(start, at);
    if (owner === 0) segments.push({ text: piece, kind: "plain" });
    else if (owner === FLASH) segments.push({ text: piece, kind: "flash" });
    else {
      const note = marks[owner - 1]!.note;
      segments.push({ text: piece, kind: "mark", ...(note === "" ? {} : { note }) });
    }
    start = at;
  }
  return segments;
}

export function currentOutlineIndex(outline: readonly { unit: number }[], unit: number): number {
  let found = -1;
  let best = -1;
  outline.forEach((entry, index) => {
    if (entry.unit > unit || entry.unit < best) return;
    best = entry.unit;
    found = index;
  });
  return found;
}
