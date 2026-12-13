import { setTranslator } from "@parkjin/agent-drivers/protocol/i18n";

export const LOCALES = ["en", "ko"] as const;
export type Locale = (typeof LOCALES)[number];

export const SOURCE_LOCALE = "en" satisfies Locale;
export type TranslatedLocale = Exclude<Locale, typeof SOURCE_LOCALE>;
export const TRANSLATED_LOCALES = LOCALES.filter((locale): locale is TranslatedLocale => locale !== SOURCE_LOCALE);

export const DEFAULT_LOCALE: Locale = "en";

export const LOCALE_NAMES: Readonly<Record<Locale, string>> = { en: "English", ko: "한국어" };

const INTL_TAGS: Readonly<Record<Locale, string>> = { en: "en-US", ko: "ko-KR" };

export type Catalog = Readonly<Record<string, string>>;
export type Message = string | { readonly message: string; readonly context: string };
export type Params = Readonly<Record<string, unknown>>;

let current: Locale = DEFAULT_LOCALE;
const catalogs = new Map<Locale, Map<string, string>>();
const pluralRules = new Map<string, Intl.PluralRules>();
const dateFormatters = new Map<string, Intl.DateTimeFormat>();

export function isLocale(value: unknown): value is Locale {
  return typeof value === "string" && (LOCALES as readonly string[]).includes(value);
}

export function setLocale(locale: Locale): void {
  current = locale;
}

export function currentLocale(): Locale {
  return current;
}

export function intlLocale(): string {
  return INTL_TAGS[current];
}

export function dateFormatter(options: Intl.DateTimeFormatOptions): Intl.DateTimeFormat {
  const key = `${intlLocale()}|${JSON.stringify(options)}`;
  let formatter = dateFormatters.get(key);
  if (formatter === undefined) {
    formatter = new Intl.DateTimeFormat(intlLocale(), options);
    dateFormatters.set(key, formatter);
  }
  return formatter;
}

export function registerCatalog(locale: Locale, catalog: Catalog): void {
  const entries = catalogs.get(locale) ?? new Map<string, string>();
  for (const [key, value] of Object.entries(catalog)) entries.set(key, value);
  catalogs.set(locale, entries);
}

export function messageKey(message: Message): string {
  return typeof message === "string" ? message : `${message.context}|${message.message}`;
}

export function t(message: Message, params?: Params): string {
  const source = typeof message === "string" ? message : message.message;
  const text = catalogs.get(current)?.get(messageKey(message)) ?? source;
  return params === undefined ? text : format(text, params);
}

// The translated message cut at its {name} slots, for putting values that aren't text (UI elements) between its words.
export function tParts<T>(message: Message, slots: Readonly<Record<string, T>>): (string | T)[] {
  const text = t(message);
  const parts: (string | T)[] = [];
  let at = 0;
  for (const match of text.matchAll(/\{([A-Za-z_$][\w$]*)\}/g)) {
    const name = match[1]!;
    if (!Object.hasOwn(slots, name)) continue;
    if (match.index > at) parts.push(text.slice(at, match.index));
    parts.push(slots[name]!);
    at = match.index + match[0].length;
  }
  if (at < text.length) parts.push(text.slice(at));
  return parts;
}

const PLACEHOLDER = /^\{([A-Za-z_$][\w$]*)(\}|\s*,\s*(plural|selectordinal)\s*,)/;
const PLURAL_OPTION = /^\s*(=\d+|zero|one|two|few|many|other)\s*\{/;

function closingBrace(text: string, open: number): number {
  let depth = 0;
  for (let i = open; i < text.length; i += 1) {
    if (text[i] === "{") depth += 1;
    else if (text[i] === "}") {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
}

function selectPlural(body: string, count: number, type: Intl.PluralRuleType): string | undefined {
  const options = new Map<string, string>();
  let rest = body;
  for (let match = PLURAL_OPTION.exec(rest); match !== null; match = PLURAL_OPTION.exec(rest)) {
    const open = match[0].length - 1;
    const close = closingBrace(rest, open);
    if (close < 0) return undefined;
    options.set(match[1]!, rest.slice(open + 1, close));
    rest = rest.slice(close + 1);
  }
  const key = `${current}|${type}`;
  let rules = pluralRules.get(key);
  if (rules === undefined) {
    rules = new Intl.PluralRules(intlLocale(), { type });
    pluralRules.set(key, rules);
  }
  return options.get(`=${count}`) ?? options.get(rules.select(count)) ?? options.get("other");
}

export function format(text: string, params: Params): string {
  let out = "";
  let at = 0;
  for (let open = text.indexOf("{"); open >= 0; open = text.indexOf("{", at)) {
    out += text.slice(at, open);
    const match = PLACEHOLDER.exec(text.slice(open));
    const name = match?.[1];
    if (match === null || name === undefined || !Object.hasOwn(params, name)) {
      out += "{";
      at = open + 1;
      continue;
    }
    if (match[2] === "}") {
      out += String(params[name]);
      at = open + match[0].length;
      continue;
    }
    const close = closingBrace(text, open);
    const count = Number(params[name]);
    const type = match[3] === "selectordinal" ? "ordinal" : "cardinal";
    const chosen = close < 0 ? undefined : selectPlural(text.slice(open + match[0].length, close), count, type);
    if (close < 0 || chosen === undefined) {
      out += "{";
      at = open + 1;
      continue;
    }
    out += format(chosen.replaceAll("#", String(count)), params);
    at = close + 1;
  }
  return out + text.slice(at);
}

setTranslator({ t, intlLocale });
