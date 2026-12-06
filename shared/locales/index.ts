import { registerCatalog, type Catalog, type Locale, type TranslatedLocale } from "../i18n.ts";

export const CATALOG_PARTS = ["shared", "ui", "server"] as const;
export type CatalogPart = (typeof CATALOG_PARTS)[number];

export type CatalogLoader = () => Promise<{ default: Catalog }>;
export type CatalogLoaders = Readonly<Record<TranslatedLocale, readonly CatalogLoader[]>>;

export async function loadCatalogs(locales: readonly Locale[], loaders: CatalogLoaders): Promise<void> {
  await Promise.all(locales.flatMap((locale) => {
    const list = Object.hasOwn(loaders, locale) ? loaders[locale as TranslatedLocale] : [];
    return list.map(async (load) => registerCatalog(locale, (await load()).default));
  }));
}
