import type { ComponentType } from "react";
import type { LucideIcon } from "lucide-react";
import type { InAppLinkOpener } from "../session/links.ts";
import type { SessionPanelSpec } from "../session/panels.tsx";

export interface AddonSection {
  title: string;
  icon: LucideIcon;
  View: ComponentType<{ active: boolean }>;
}

export interface ClientAddons {
  sections: Readonly<Record<string, AddonSection>>;
  panels: Readonly<Record<string, readonly SessionPanelSpec[]>>;
  links: Readonly<Record<string, InAppLinkOpener>>;
}
