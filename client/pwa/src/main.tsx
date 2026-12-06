import "./styles.css";
import { bootLocale } from "../../core/ui/locale-boot.ts";

void bootLocale().then(() => import("./start.tsx"));
