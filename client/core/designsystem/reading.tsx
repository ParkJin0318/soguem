import type { ReactNode } from "react";
import { Card, Heading, Text } from "./ui/index.ts";
import { Collapsible } from "./kit.tsx";
import { intlLocale } from "../../../shared/i18n.ts";
import "./reading.css";

export function CollapsibleCard(props: { title: string; count: number; initiallyExpanded?: boolean; children: ReactNode }) {
  return (
    <Card className="card reading-collapsible" data-style="outline" variant="transparent" padding={3}>
      <Collapsible
        title={props.title} defaultOpen={props.initiallyExpanded ?? false}
        trailing={<Text type="supporting" color="secondary" hasTabularNumbers>{props.count}</Text>}
      >
        <div className="reading-collapsible-body">{props.children}</div>
      </Collapsible>
    </Card>
  );
}

export function ReadingHeader(props: { leading?: ReactNode; title: ReactNode; meta: ReactNode; actions?: ReactNode }) {
  return (
    <header className="reading-header">
      <div className="readable reading-header-row">
        {props.leading}
        <div className="reading-heading">
          <Heading level={1} className="reading-title">{props.title}</Heading>
          <Text as="div" type="supporting" color="secondary" className="reading-meta">{props.meta}</Text>
        </div>
        {props.actions !== undefined && props.actions !== false && <div className="reading-actions">{props.actions}</div>}
      </div>
    </header>
  );
}

export function dayTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime()) || date.getFullYear() < 1970) return "";
  return date.toLocaleString(intlLocale(), { month: "long", day: "numeric", hour: "2-digit", minute: "2-digit", hour12: false });
}
