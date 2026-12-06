import { tokensLabel } from "../../../shared/session/context-usage.ts";
import { intlLocale, t } from "../../../shared/i18n.ts";

export function amountLabel(value: number): string {
  if (value < 999_950_000) return tokensLabel(value);
  const text = (value / 1_000_000_000).toFixed(2).replace(/\.?0+$/, "");
  return `${text}B`;
}

export function exactLabel(value: number): string {
  const text = value.toLocaleString(intlLocale());
  return t("{text} {value, plural, one {token} other {tokens}}", { text, value });
}
