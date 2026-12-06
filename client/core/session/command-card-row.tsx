import { memo, useContext, useState } from "react";
import { Check, Copy } from "lucide-react";
import type { CardAction, CardHeatmap, CardMeter, CardRow, CommandCard } from "../../../shared/session/command-card.ts";
import { t } from "../../../shared/i18n.ts";
import { Card, ChatMessage, ChatMessageBubble } from "../designsystem/ui/index.ts";
import { Button, CopyButton, ProgressBar, Spinner } from "../designsystem/index.ts";
import { ContextBreakdown } from "./composer-panels.tsx";
import { TurnBoxContext } from "./wrap-up-row.tsx";

function meterRole(fraction: number): { role?: "red" | "yellow" } {
  return fraction >= 0.9 ? { role: "red" } : fraction >= 0.75 ? { role: "yellow" } : {};
}

export function CommandText(props: { name: string; rest?: string }) {
  const rest = props.rest ?? "";
  return <span><span className="ss-cmdchip" data-lead={rest === "" ? undefined : ""}>{props.name}</span>{rest}</span>;
}

export const CommandCardRow = memo(function CommandCardRow(props: { card: CommandCard }) {
  const { card } = props;
  const actions = useContext(TurnBoxContext);
  const empty = !card.loading && card.sections.length === 0 && card.context === undefined && card.heatmap === undefined;
  return (
    <div className="ss-cmdrow">
      <ChatMessage sender="user">
        <ChatMessageBubble className="ss-bubble selectable"><CommandText name={card.command} /></ChatMessageBubble>
      </ChatMessage>
      <Card className="ss-cmdcard" padding={4} aria-label={card.title}>
        <div className="ss-cmdcard-title">
          <span className="ss-cmdcard-name">{card.title}</span>
          {card.summary !== undefined && <span className="ss-cmdcard-summary ss-digits">{card.summary}</span>}
        </div>
        {card.loading === true && <div className="ss-cmdcard-line" role="status"><Spinner size={12} /><span>{t("Loading…")}</span></div>}
        {empty && <div className="ss-cmdcard-line">{card.empty ?? t("Nothing to show.")}</div>}
        {card.context !== undefined && <div className="ss-context ss-cmdcard-context"><ContextBreakdown usage={card.context} /></div>}
        {card.heatmap !== undefined && <Heatmap heatmap={card.heatmap} />}
        {card.sections.map((section, index) => (
          <section key={index} className="ss-cmdcard-section" aria-label={section.heading}>
            {section.heading !== undefined && <h4 className="ss-cmdcard-heading">{section.heading}</h4>}
            {section.meters?.map((meter) => <Meter key={meter.label} meter={meter} />)}
            {section.rows !== undefined && section.rows.length > 0 && (
              <dl className="ss-cmdcard-rows">
                {section.rows.map((row) => <Row key={row.label} row={row} />)}
              </dl>
            )}
            {section.note !== undefined && <p className="ss-cmdcard-note">{section.note}</p>}
          </section>
        ))}
        {card.actions !== undefined && card.actions.length > 0 && (
          <div className="ss-cmdcard-actions">
            {card.actions.map((action) => (
              <ActionButton key={action.label} action={action} compose={actions?.compose} />
            ))}
          </div>
        )}
      </Card>
    </div>
  );
});

function Meter(props: { meter: CardMeter }) {
  const { meter } = props;
  return (
    <div className="ss-cmdcard-meter">
      <div className="ss-cmdcard-meter-head">
        <span>{meter.label}</span>
        <span className="ss-digits ss-cmdcard-meter-value">{meter.value}</span>
      </div>
      <ProgressBar value={meter.fraction} height={6} label={`${meter.label} ${meter.value}`} {...meterRole(meter.fraction)} />
      {meter.detail !== undefined && <div className="ss-cmdcard-meter-detail ss-digits">{meter.detail}</div>}
    </div>
  );
}

function Row(props: { row: CardRow }) {
  const { row } = props;
  return (
    <div className="ss-cmdcard-row">
      <dt>{row.label}</dt>
      <dd className="ss-digits selectable">
        <span className="ss-cmdcard-value">{row.value}</span>
        {row.copy === true && <CopyButton text={row.value} />}
      </dd>
    </div>
  );
}

function Heatmap(props: { heatmap: CardHeatmap }) {
  const { heatmap } = props;
  return (
    <figure className="ss-heatmap">
      <div className="ss-heatmap-grid" role="img" aria-label={heatmap.summary}>
        {Array.from({ length: heatmap.firstWeekday }, (_, index) => <span key={`pad-${index}`} className="ss-heatmap-pad" />)}
        {heatmap.days.map((day) => <span key={day.date} className="ss-heatmap-day" data-level={day.level} title={day.label} />)}
      </div>
      <figcaption className="ss-cmdcard-note">{heatmap.summary}</figcaption>
    </figure>
  );
}

function ActionButton(props: { action: CardAction; compose: ((text: string) => void) | undefined }) {
  const { action, compose } = props;
  const [copied, setCopied] = useState(false);
  if (action.kind === "copy") {
    return (
      <Button
        size="sm"
        onClick={() => {
          void navigator.clipboard.writeText(action.text).then(() => {
            setCopied(true);
            setTimeout(() => setCopied(false), 1200);
          }, () => undefined);
        }}
      >
        {copied ? <Check size={13} /> : <Copy size={13} />}{copied ? t("Copied") : action.label}
      </Button>
    );
  }
  if (compose === undefined) return null;
  return <Button size="sm" title={t("Puts {command} in the input", { command: action.command })} onClick={() => compose(`${action.command} `)}>{action.label}</Button>;
}
