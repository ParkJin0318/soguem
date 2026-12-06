const MAX_INLINE_CHARACTERS = 800;
const MAX_INLINE_NEWLINES = 2;
export const MAX_EXPAND_CHARACTERS = 100_000;

const PLACEHOLDER = /\[Pasted text #(\d+)(?: \+\d+ lines)?\]/g;

export function normalizePaste(text: string): string {
  return text.replace(/\r\n?/g, "\n").replace(/\t/g, "    ");
}

export function shouldCollapse(text: string): boolean {
  return text.length > MAX_INLINE_CHARACTERS || newlineCount(text) > MAX_INLINE_NEWLINES;
}

function newlineCount(text: string): number {
  let count = 0;
  for (const char of text) if (char === "\n") count += 1;
  return count;
}

export function pastePlaceholder(id: number, text: string): string {
  const lines = newlineCount(text);
  return lines === 0 ? `[Pasted text #${id}]` : `[Pasted text #${id} +${lines} lines]`;
}

export function expandPastes(draft: string, pastes: ReadonlyMap<number, string>): { text: string } | { missing: number } {
  let missing: number | undefined;
  const text = draft.replace(PLACEHOLDER, (whole, id: string) => {
    const body = pastes.get(Number(id));
    if (body === undefined) {
      missing ??= Number(id);
      return whole;
    }
    return body;
  });
  return missing === undefined ? { text } : { missing };
}

export function referencedPastes(draft: string, pastes: ReadonlyMap<number, string>): Map<number, string> {
  const used = new Map<number, string>();
  for (const match of draft.matchAll(PLACEHOLDER)) {
    const id = Number(match[1]);
    const body = pastes.get(id);
    if (body !== undefined) used.set(id, body);
  }
  return used;
}

export function renumberPastes(
  display: string, pastes: Readonly<Record<number, string>>, next: () => number,
): { display: string; pastes: Map<number, string> } {
  const renumbered = new Map<number, string>();
  const mapping = new Map<number, number>();
  const text = display.replace(PLACEHOLDER, (whole, id: string) => {
    const old = Number(id);
    const body = pastes[old];
    if (body === undefined) return whole;
    let fresh = mapping.get(old);
    if (fresh === undefined) {
      fresh = next();
      mapping.set(old, fresh);
      renumbered.set(fresh, body);
    }
    return pastePlaceholder(fresh, body);
  });
  return { display: text, pastes: renumbered };
}
