import { currentLocale, isLocale, setLocale, SOURCE_LOCALE, type Locale } from "../../../shared/i18n.ts";
import { loadCatalogs } from "../../../shared/locales/index.ts";
import { UI_CATALOGS } from "../../../shared/locales/ui.ts";

export const LOCALE_STORAGE_KEY = "soguem.locale";

export function storedLocale(): Locale | undefined {
  try {
    const raw = localStorage.getItem(LOCALE_STORAGE_KEY);
    return isLocale(raw) ? raw : undefined;
  } catch {
    return undefined;
  }
}

export async function bootLocale(): Promise<void> {
  const locale = storedLocale();
  if (locale !== undefined) setLocale(locale);
  try {
    await loadCatalogs([currentLocale()], UI_CATALOGS);
  } catch (error) {
    console.error(error);
    setLocale(SOURCE_LOCALE);
  }
  document.documentElement.lang = currentLocale();
}
