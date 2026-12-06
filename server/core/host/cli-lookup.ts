const MIN_PREFIX = 4;

export function pickByID<T>(items: readonly T[], input: string, idOf: (item: T) => string, noun: string): T {
  const id = input.trim();
  const exact = items.find((item) => idOf(item) === id);
  if (exact !== undefined) return exact;
  const prefix = id.toLowerCase();
  const matches = prefix.length < MIN_PREFIX ? [] : items.filter((item) => idOf(item).toLowerCase().startsWith(prefix));
  if (matches.length === 1) return matches[0]!;
  if (matches.length === 0) throw new Error(`없는 ${noun} id 입니다: ${id}`);
  const shown = matches.slice(0, 5).map(idOf).join(", ");
  throw new Error(`${noun} id 가 ${matches.length}개 맞습니다: ${shown}${matches.length > 5 ? " …" : ""} — 더 길게 적어 주십시오`);
}
