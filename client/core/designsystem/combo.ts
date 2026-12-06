export interface ComboOption {
  value: string;
  detail?: string;
  group?: string;
  recommended?: boolean;
}

const canonical = (text: string): string => text.normalize("NFC").toLowerCase();

export function filterComboOptions<T extends ComboOption>(options: readonly T[], text: string): T[] {
  const query = canonical(text.trim());
  if (query === "") return [...options];
  return options.filter((option) => canonical(option.value).includes(query) || (option.detail !== undefined && canonical(option.detail).includes(query)));
}

export function steppedIndex(current: number, count: number, step: 1 | -1): number {
  if (count === 0) return -1;
  if (current < 0) return step === 1 ? 0 : count - 1;
  return (current + step + count) % count;
}
