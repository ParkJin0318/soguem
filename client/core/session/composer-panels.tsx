import { useEffect, useRef, useState, type ReactNode } from "react";
import { Check } from "lucide-react";
import { Divider, Item, Popover, Text } from "../designsystem/ui/index.ts";
import {
  barSegments, categoryLabel, categoryRole, categoryShare, listedCategories, tokensLabel, usageFraction,
  type ContextUsage, type ContextUsageCategory,
} from "../../../shared/session/context-usage.ts";
import type { CardSection } from "../../../shared/session/command-card.ts";
import type { LiveSessionStatus } from "../../../shared/session/conversation-model.ts";
import { contextWindowLabel, costLabel, rateLimitWarning } from "../../../shared/session/conversation-presentation.ts";
import { t } from "../../../shared/i18n.ts";
import { Button, ProgressBar, Spinner } from "../designsystem/index.ts";
import { percentLabel } from "./local.ts";
import { useSessionIntent } from "./use-session.ts";

export interface PickerRow {
  id: string;
  title: string;
  detail?: string;
  trailing?: string;
  enabled: boolean;
  action: () => void;
}

export interface PickerContent {
  title: string;
  note?: string;
  rows: PickerRow[] | null;
  empty: string;
}

export function SlidePanel(props: { children: ReactNode; className?: string }) {
  return <div className={`ss-panel ${props.className ?? ""}`}>{props.children}</div>;
}

export function PickerPanel(props: { content: PickerContent; selection: number; onHover: (index: number) => void }) {
  const { content, selection } = props;
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    list.current?.querySelector(`[data-index="${selection}"]`)?.scrollIntoView({ block: "nearest" });
  }, [selection]);
  return (
    <SlidePanel>
      <div className="ss-panel-head">
        <Text type="label" weight="semibold" maxLines={1}>{content.title}</Text>
        <span className="spacer" />
        <Text type="supporting" color="secondary" className="ss-panel-keys">{t("↑↓ choose · ⏎ select · esc close")}</Text>
      </div>
      {content.note !== undefined && <div className="ss-panel-note">{content.note}</div>}
      {content.rows === null ? (
        <div className="ss-panel-line"><Spinner size={12} /><span>{t("Loading.")}</span></div>
      ) : content.rows.length === 0 ? (
        <div className="ss-panel-line">{content.empty}</div>
      ) : (
        <div ref={list} className="ss-panel-list" role="listbox">
          {content.rows.map((row, index) => (
            <Item
              key={row.id} role="option" aria-selected={index === selection && row.enabled} density="compact" data-index={index}
              isDisabled={!row.enabled} isHighlighted={index === selection && row.enabled} labelLines={1} descriptionLines={1}
              onMouseDown={(event: React.MouseEvent) => event.preventDefault()}
              onMouseEnter={() => props.onHover(index)} onClick={row.action}
              label={row.title} {...(row.detail !== undefined && row.detail !== "" ? { description: row.detail } : {})}
              {...(row.trailing !== undefined && row.trailing !== "" ? { endContent: <Text type="supporting" color="secondary">{row.trailing}</Text> } : {})}
            />
          ))}
        </div>
      )}
    </SlidePanel>
  );
}

export function ContextRing(props: { fraction: number }) {
  const radius = 4.75;
  const length = 2 * Math.PI * radius;
  const shown = Math.max(0.02, Math.min(1, props.fraction));
  return (
    <svg width="12" height="12" viewBox="0 0 12 12" className="ss-ring" data-high={props.fraction > 0.8}>
      <circle cx="6" cy="6" r={radius} className="ss-ring-track" />
      <circle
        cx="6" cy="6" r={radius} className="ss-ring-fill"
        strokeDasharray={length} strokeDashoffset={length * (1 - shown)} transform="rotate(-90 6 6)"
      />
    </svg>
  );
}

export function ContextPopover(props: { sessionID: string; status: LiveSessionStatus; onClose: () => void }) {
  const usage = props.status.contextUsage;
  const cost = costLabel(props.status);
  const limit = rateLimitWarning(props.status);
  const intent = useSessionIntent();
  const [plan, setPlan] = useState<CardSection | null | undefined>(undefined);
  useEffect(() => {
    let cancelled = false;
    intent("session.planMeters", { id: props.sessionID }).then(
      (section) => { if (!cancelled) setPlan(section); },
      () => { if (!cancelled) setPlan(null); },
    );
    return () => { cancelled = true; };
  }, [intent, props.sessionID]);
  const detail = () => {
    props.onClose();
    void intent("session.card", { id: props.sessionID, card: "usage" }).catch(() => undefined);
  };
  return (
    <div className="ss-context">
      <div className="hstack">
        <Text type="label" weight="semibold">{t("Context window")}</Text>
        <span className="spacer" />
        {usage && (
          <span className="ss-digits muted">
            {tokensLabel(usage.totalTokens)} / {contextWindowLabel(props.status)} · {percentLabel(usageFraction(usage))}
          </span>
        )}
      </div>
      {usage ? <ContextBreakdown usage={usage} /> : <div className="hstack muted"><Spinner size={12} /><span>{t("Fetching usage.")}</span></div>}
      {plan === undefined && <><div className="ss-rule" /><div className="hstack muted" role="status"><Spinner size={12} /><span>{t("Fetching plan limits.")}</span></div></>}
      {plan !== undefined && plan !== null && (
        <>
          <div className="ss-rule" />
          <Text as="div" type="label" weight="semibold">{plan.heading ?? t("Plan limits")}</Text>
          {plan.meters?.map((meter) => (
            <div key={meter.label} className="ss-plan-meter">
              <div className="hstack ss-context-row">
                <span>{meter.label}</span>
                <span className="spacer" />
                <span className="ss-digits">{meter.value}</span>
              </div>
              <ProgressBar value={meter.fraction} height={4} label={`${meter.label} ${meter.value}`} {...planRole(meter.fraction)} />
              {meter.detail !== undefined && <Text as="div" type="supporting" color="secondary">{meter.detail}</Text>}
            </div>
          ))}
          {plan.note !== undefined && <Text as="div" type="supporting" color="secondary">{plan.note}</Text>}
        </>
      )}
      {(cost !== undefined || (limit !== undefined && (plan === null || plan === undefined))) && (
        <>
          <div className="ss-rule" />
          {cost !== undefined && (
            <div className="hstack ss-context-row">
              <span>{t("Session cost")}</span>
              <span className="spacer" />
              <span className="ss-digits">{cost}</span>
            </div>
          )}
          {limit !== undefined && (plan === null || plan === undefined) && <Text as="div" type="supporting" color="secondary">{limit.text}</Text>}
        </>
      )}
      <div className="ss-context-more"><Button variant="ghost" size="sm" onClick={detail}>{t("Show details")}</Button></div>
    </div>
  );
}

export function ContextBreakdown(props: { usage: ContextUsage }) {
  const { usage } = props;
  if (listedCategories(usage).length === 0) {
    return <ProgressBar value={usageFraction(usage)} label={t("Context window")} {...meterRole(usageFraction(usage))} />;
  }
  return (
    <>
      <ContextBar usage={usage} />
      <div className="ss-context-rows">
        {listedCategories(usage).map((category) => <ContextRow key={category.name} category={category} usage={usage} />)}
      </div>
      {usage.isAutoCompactEnabled && usage.autoCompactThreshold !== undefined && usage.autoCompactThreshold !== null && (
        <>
          <div className="ss-rule" />
          <Text as="div" type="supporting" color="secondary">{t("Compacts automatically at {autoCompactThreshold} tokens.", { autoCompactThreshold: tokensLabel(usage.autoCompactThreshold) })}</Text>
        </>
      )}
    </>
  );
}

function planRole(fraction: number): { role?: "red" | "yellow" } {
  return fraction >= 0.9 ? { role: "red" } : fraction >= 0.75 ? { role: "yellow" } : {};
}

function meterRole(fraction: number): { role?: "red" | "yellow" } {
  return fraction >= 0.95 ? { role: "red" } : fraction >= 0.8 ? { role: "yellow" } : {};
}

function ContextRow(props: { category: ContextUsageCategory; usage: ContextUsage }) {
  const { category, usage } = props;
  const muted = category.kind === "deferred" || category.kind === "free";
  return (
    <div className="hstack ss-context-row" data-muted={muted}>
      <span className="ss-swatch" data-role={categoryRole(category)} data-hollow={category.kind === "deferred"} />
      <span>{categoryLabel(category)}</span>
      {category.kind === "deferred" && <Text type="supporting" color="secondary">{t("Loads on use")}</Text>}
      <span className="spacer" />
      <span>{tokensLabel(category.tokens)}</span>
      <span className="ss-context-share">{percentLabel(categoryShare(usage, category))}</span>
    </div>
  );
}

function ContextBar(props: { usage: ContextUsage }) {
  return (
    <div className="ss-context-bar">
      {barSegments(props.usage).map((category) => (
        <span
          key={category.name} className="ss-swatch-fill" data-role={categoryRole(category)}
          style={{ width: `max(2px, ${categoryShare(props.usage, category) * 100}%)` }}
        />
      ))}
    </div>
  );
}

export interface BarMenuItem {
  id: string;
  title: string;
  subtitle?: string;
  checked?: boolean;
  icon?: ReactNode;
  onSelect: () => void;
}

export function BarPopover(props: {
  open: boolean; onToggle: () => void; onClose: () => void; align: "left" | "right"; label: string;
  trigger: ReactNode; children: ReactNode; className?: string; shake?: "a" | "b" | undefined;
  optional?: 1 | 2 | undefined;
}) {
  const { open, onClose } = props;
  const pressedOpen = useRef<boolean | null>(null);
  useEffect(() => {
    if (!open) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.stopPropagation();
      onClose();
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, [open, onClose]);
  return (
    <Popover
      isOpen={open} onOpenChange={(next) => { if (!next && open) onClose(); }} placement="above" alignment={props.align === "left" ? "start" : "end"}
      label={props.label} padding={1} width="max-content" hasAutoFocus={false} {...(props.className !== undefined ? { className: props.className } : {})}
      content={props.children}
    >
      {(trigger) => (
        <span
          ref={trigger.ref} className="ss-bar-anchor" data-shake={props.shake} data-optional={props.optional}
          onPointerDownCapture={() => { pressedOpen.current = open; }}
          onClick={() => {
            const wasOpen = pressedOpen.current ?? open;
            pressedOpen.current = null;
            if (wasOpen === open || !wasOpen) props.onToggle();
          }}
        >
          {props.trigger}
        </span>
      )}
    </Popover>
  );
}

export function BarMenuHeader(props: { children: ReactNode }) {
  return <Text as="div" type="supporting" color="secondary" weight="medium" className="ss-bar-menu-head">{props.children}</Text>;
}

export function BarMenuNote(props: { children: ReactNode }) {
  return <Text as="div" type="body" color="secondary" className="ss-bar-menu-note">{props.children}</Text>;
}

export function BarMenuRow(props: { item: BarMenuItem; onDone: () => void }) {
  const { item } = props;
  return (
    <Item
      role="menuitemradio" aria-checked={item.checked === true} density="compact" align="first-line"
      onClick={() => { props.onDone(); item.onSelect(); }}
      startContent={<span className="ss-bar-menu-check">{item.checked === true ? <Check size={14} /> : item.icon}</span>}
      label={item.title} {...(item.subtitle !== undefined && item.subtitle !== "" ? { description: item.subtitle } : {})}
    />
  );
}

export interface BarMenuGroup {
  header: string;
  items: BarMenuItem[];
}

export interface BarMenuContent {
  header?: string;
  note?: string;
  items: BarMenuItem[];
  groups?: BarMenuGroup[];
}

export function BarMenu(props: { content: BarMenuContent; onClose: () => void }) {
  const { content } = props;
  return (
    <div className="ss-bar-menu" role="menu">
      {content.header !== undefined && <BarMenuHeader>{content.header}</BarMenuHeader>}
      {content.note !== undefined && <BarMenuNote>{content.note}</BarMenuNote>}
      {content.items.map((item) => <BarMenuRow key={item.id} item={item} onDone={props.onClose} />)}
      {content.groups?.map((group, index) => (
        <div key={group.header} role="group" aria-label={group.header} className="ss-bar-menu-group">
          {(index > 0 || content.items.length > 0) && <Divider />}
          <BarMenuHeader>{group.header}</BarMenuHeader>
          {group.items.map((item) => <BarMenuRow key={item.id} item={item} onDone={props.onClose} />)}
        </div>
      ))}
    </div>
  );
}
