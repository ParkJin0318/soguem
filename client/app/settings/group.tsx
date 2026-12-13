import { useId, type ReactNode } from "react";
import { useEntryAnimation } from "../../core/designsystem/ui/index.ts";
import { Heading } from "../../core/designsystem/ui/index.ts";
import { InfoTip } from "../../core/designsystem/ui/index.ts";
import { Section } from "../../core/designsystem/ui/index.ts";
import { Text } from "../../core/designsystem/ui/index.ts";
import { cn } from "../../core/designsystem/cn.ts";
import { FieldScope, useRise } from "../../core/designsystem/index.ts";
import { t } from "../../../shared/i18n.ts";

export function SettingsGroup(props: { title: string; description?: ReactNode; summary?: ReactNode; trailing?: ReactNode; children?: ReactNode }) {
  const entry = useEntryAnimation("fadeIn");
  const rise = useRise();
  return (
    <Section variant="transparent" padding={0} className={cn("settings-group", rise.className ?? entry)} style={rise.style} aria-label={props.title}>
      <div className="settings-group-head">
        <div className="settings-group-titles">
          <Heading level={4} accessibilityLevel={3}>{props.title}</Heading>
          {props.description != null && props.description !== "" && (
            <Text as="div" type="supporting" color="secondary" className="settings-group-description">{props.description}</Text>
          )}
        </div>
        {props.summary != null && <Text as="div" type="supporting" color="secondary" hasTabularNumbers className="settings-group-summary">{props.summary}</Text>}
        {props.trailing}
      </div>
      <div className="settings-group-rows">{props.children}</div>
    </Section>
  );
}

export function SettingRow(props: {
  title: string;
  description?: ReactNode;
  help?: string;
  accessory?: ReactNode;
  control?: ReactNode;
  detail?: ReactNode;
  width?: "field" | "auto";
  notice?: ReactNode;
}) {
  const id = useId();
  const labelID = `${id}-label`;
  return (
    <div className="setting-row" role="group" aria-labelledby={labelID}>
      <FieldScope id={id}>
        <div className="setting-line">
          <div className="setting-text">
            <span className="setting-title">
              <label id={labelID} htmlFor={id} className="setting-label text-item text-ink">{props.title}</label>
              {props.help !== undefined && <InfoTip content={props.help} label={t("{title} help", { title: props.title })} size="sm" />}
              {props.accessory}
            </span>
            {props.description != null && props.description !== "" && (
              <div className="setting-description text-body text-ink-secondary">{props.description}</div>
            )}
          </div>
          {props.control != null && <div className="setting-control" data-width={props.width ?? "auto"}>{props.control}</div>}
        </div>
        {props.detail != null && <div className="setting-detail">{props.detail}</div>}
        {props.notice}
      </FieldScope>
    </div>
  );
}

export function SettingsPageHead(props: { title: string; lead: string; trailing?: ReactNode }) {
  return (
    <header className="settings-page-head">
      <div className="settings-page-text">
        <Heading level={2}>{props.title}</Heading>
        {props.lead !== "" && <div className="settings-page-lead text-body text-ink-secondary">{props.lead}</div>}
      </div>
      {props.trailing !== undefined && <div className="settings-page-trailing">{props.trailing}</div>}
    </header>
  );
}
