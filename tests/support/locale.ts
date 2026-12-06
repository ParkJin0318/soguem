import { setLocale, TRANSLATED_LOCALES } from "../../shared/i18n.ts";
import { loadCatalogs } from "../../shared/locales/index.ts";
import { SERVER_CATALOGS } from "../../shared/locales/server.ts";
import { UI_CATALOGS } from "../../shared/locales/ui.ts";

await loadCatalogs(TRANSLATED_LOCALES, UI_CATALOGS);
await loadCatalogs(TRANSLATED_LOCALES, SERVER_CATALOGS);
setLocale("ko");
