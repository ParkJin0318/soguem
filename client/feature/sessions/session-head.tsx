import type { ReactNode } from "react";
import { Heading } from "../../core/designsystem/ui/index.ts";
import { Toolbar } from "../../core/designsystem/ui/index.ts";
import { t } from "../../../shared/i18n.ts";

export function SessionHead(props: { title: ReactNode; sub?: ReactNode; facts?: readonly ReactNode[]; meta?: ReactNode; tools?: ReactNode; toolsLabel?: string }) {
  const facts = (props.facts ?? []).filter((fact) => fact !== undefined && fact !== null && fact !== false && fact !== "");
  return (
    <header className="ss-detail-head">
      <div className="ss-detail-heading">
        {props.title}
        {(props.sub !== undefined || facts.length > 0) && (
          <div className="ss-detail-sub">
            {props.sub}
            {facts.map((fact, index) => (
              <span key={index} className="ss-detail-fact">
                {(index > 0 || props.sub !== undefined) && <span className="ss-detail-dot" aria-hidden>·</span>}
                {fact}
              </span>
            ))}
          </div>
        )}
      </div>
      {props.meta}
      {props.tools !== undefined && <Toolbar label={props.toolsLabel ?? t("Session actions")} size="sm" className="ss-head-tools" endContent={props.tools} />}
    </header>
  );
}

export function HeadTitle(props: { children: ReactNode; title?: string; onDoubleClick?: () => void }) {
  return (
    <div className="ss-detail-title" title={props.title} onDoubleClick={props.onDoubleClick}>
      <Heading level={3} maxLines={1}>{props.children}</Heading>
    </div>
  );
}

export function HeadPath(props: { children: string }) {
  return <span className="caption truncate ss-truncate-head"><bdi>{props.children}</bdi></span>;
}
