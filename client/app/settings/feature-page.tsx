import { Card } from "../../core/designsystem/ui/index.ts";
import { Switch } from "../../core/designsystem/ui/index.ts";
import type { ReactNode } from "react";
import type { ModuleID, SettingsCheckItem } from "../../../shared/protocol/app.ts";
import type { FeatureNode } from "../../../shared/sidebar.ts";
import { Button, Empty, ToggleRow } from "../../core/designsystem/index.ts";
import { SettingsGroup, SettingsPageHead } from "./group.tsx";
import type { Settings } from "./page.ts";
import { ReadinessRows, type featureLook } from "./pickers.tsx";
import { t } from "../../../shared/i18n.ts";

export function FeaturePage(props: {
  feature: FeatureNode;
  look: ReturnType<typeof featureLook>;
  settings: Settings;
  enabled: readonly ModuleID[];
  own: (module: ModuleID) => ReactNode;
  lasting: (module: ModuleID) => ReactNode;
  items: (module: ModuleID) => SettingsCheckItem[];
  childLook: (module: ModuleID) => ReturnType<typeof featureLook>;
  onFlip: (id: ModuleID, on: boolean) => void;
}) {
  const { feature, look, enabled } = props;
  const checked = enabled.includes(feature.module);
  const own = checked ? props.own(feature.module) : undefined;
  const lasting = props.lasting(feature.module);
  const items = checked ? props.items(feature.module) : [];
  const missing = items.filter((item) => !item.ok).length;
  const lead = `${look.description}${look.needs === "" ? "" : t(" Also turns on {needs}.", { needs: look.needs })}`;
  return (
    <>
      <SettingsPageHead
        title={look.title} lead={lead}
        trailing={<Switch label={t("Turn on {title}", { title: look.title })} isLabelHidden value={checked} onChange={(next) => props.onFlip(feature.module, next)} />}
      />
      {!checked && (
        <Card padding={4} className="settings-off">
          <span className="settings-off-text">
            <span className="text-item text-ink">{t({ message: "Off", context: "settings" })}</span>
            <span className="text-body text-ink-secondary">
              {feature.section === undefined
                ? t("Turn it on to see this feature's settings and setup status here.")
                : t("Turn it on to add a {title} tab to the sidebar and see this feature's settings and setup status here.", { title: look.title })}
            </span>
          </span>
          <Button onClick={() => props.onFlip(feature.module, true)}>{t("Turn on")}</Button>
        </Card>
      )}
      {own}
      {lasting}
      {feature.children.length > 0 && (
        <SettingsGroup title={t("Sub-features")} description={t("Turned on and off separately from the parent feature.")}>
          {feature.children.map((id) => {
            const child = props.childLook(id);
            const on = enabled.includes(id);
            const body = on ? props.own(id) : undefined;
            const childItems = on ? props.items(id) : [];
            return (
              <div key={id} className="settings-child">
                <ToggleRow label={child.title} hint={child.description} checked={on} onChange={(next) => props.onFlip(id, next)} />
                {(body !== undefined || childItems.length > 0) && (
                  <div className="settings-child-body">
                    {body}
                    {childItems.length > 0 && <ReadinessRows items={childItems} settings={props.settings} />}
                  </div>
                )}
              </div>
            );
          })}
        </SettingsGroup>
      )}
      {items.length > 0 && (
        <SettingsGroup
          title={t("Setup status")}
          summary={missing === 0 ? t("All set") : t("{missing} of {itemsCount} missing", { missing, itemsCount: items.length })}
        >
          <ReadinessRows items={items} settings={props.settings} />
        </SettingsGroup>
      )}
      {checked && own === undefined && lasting === undefined && items.length === 0 && feature.children.length === 0 && (
        <Empty title={t("Nothing to configure.")} />
      )}
    </>
  );
}
