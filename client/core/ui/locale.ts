import { useEffect } from "react";
import { LOCALE_TOPIC, type LocaleStateValue } from "../../../shared/protocol/app.ts";
import { currentLocale, isLocale } from "../../../shared/i18n.ts";
import { useTopic } from "../data/hooks.ts";
import { LOCALE_STORAGE_KEY, storedLocale } from "./locale-boot.ts";

export function useLocaleSync(): void {
  const locale = useTopic<LocaleStateValue>(LOCALE_TOPIC)?.locale;
  useEffect(() => {
    if (!isLocale(locale) || locale === currentLocale()) return;
    try {
      localStorage.setItem(LOCALE_STORAGE_KEY, locale);
    } catch {
      return;
    }
    if (storedLocale() === locale) location.reload();
  }, [locale]);
}
