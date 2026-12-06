import "../core/designsystem/theme/index.css";
import { applyStoredTheme } from "../core/designsystem/theme/theme.ts";
import { bootLocale } from "../core/ui/locale-boot.ts";

applyStoredTheme();
void bootLocale().then(() => import("./start.tsx"));
