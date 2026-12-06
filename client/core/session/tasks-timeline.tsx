import type { BackgroundTaskList } from "../../../shared/session/background-work.ts";
import { backgroundTimeline, type TimelineBar } from "../../../shared/session/background-timeline.ts";
import { t } from "../../../shared/i18n.ts";
import { useNow } from "../designsystem/index.ts";
import { Text } from "../designsystem/ui/index.ts";

export function TasksTimeline(props: {
  list: BackgroundTaskList;
  active: boolean;
  onOpenAgent: (toolUseID: string) => void;
  onSelectTask: (taskID: string) => void;
}) {
  const now = useNow(props.active && props.list.running.length > 0, 1_000);

  const timeline = backgroundTimeline(props.list, now);
  if (timeline === undefined) {
    return <div className="ss-tl-empty"><Text type="body" color="secondary">{t("No tasks have timing information.")}</Text></div>;
  }

  const activate = (bar: TimelineBar) => {
    if (bar.opensTranscript && bar.toolUseID !== undefined) props.onOpenAgent(bar.toolUseID);
    else props.onSelectTask(bar.id);
  };

  return (
    <div className="ss-tl">
      <div className="ss-tl-head">
        <Text type="supporting" color="secondary" hasTabularNumbers>{timeline.summary}</Text>
        <span className="spacer" />
        <div className="ss-tl-legend">
          {timeline.legend.map((entry) => (
            <span key={entry.state} className="ss-tl-legend-item" data-state={entry.state}>
              <span className="ss-tl-dot" />
              <Text type="supporting" color="secondary">{entry.label}</Text>
            </span>
          ))}
        </div>
      </div>

      <div className="ss-tl-axis" aria-hidden="true">
        {timeline.ticks.map((tick) => (
          <span key={`${tick.at}:${tick.label}`} className="ss-tl-tick" style={{ left: `${tick.at * 100}%` }}>{tick.label}</span>
        ))}
        {timeline.gaps.map((gap) => (
          <span key={`gap:${gap.at}`} className="ss-tl-gap" style={{ left: `${gap.at * 100}%` }}>⋯ {gap.label}</span>
        ))}
      </div>

      <div className="ss-tl-rows" role="list">
        {timeline.now !== undefined && <div className="ss-tl-now" style={{ left: `${timeline.now * 100}%` }} aria-hidden="true" />}
        {timeline.bars.map((bar) => {
          const width = Math.max(1.2, (bar.to - bar.from) * 100);
          return (
            <button
              key={bar.id} type="button" role="listitem" className="ss-tl-row" title={bar.hint}
              style={{ paddingLeft: `${bar.depth * 14 + 4}px` }}
              onClick={() => activate(bar)}
            >
              <div className="ss-tl-meta">
                <Text type="supporting" color="secondary" className="ss-tl-badge">{bar.badge}</Text>
                <span className="ss-tl-title truncate">{bar.title}</span>
                <span className="spacer" />
                <Text type="supporting" color="secondary" hasTabularNumbers>{bar.duration}</Text>
              </div>
              <div className="ss-tl-track">
                <span
                  className="ss-tl-bar" data-state={bar.state}
                  style={{ left: `${bar.from * 100}%`, width: `${Math.min(100 - bar.from * 100, width)}%` }}
                />
              </div>
            </button>
          );
        })}
      </div>

      {timeline.hidden > 0 && (
        <Text as="div" type="supporting" color="tertiary" className="ss-tl-hidden">
          {t("Left {hidden, plural, one {# task} other {# tasks}} without timestamps out of the timeline.", { hidden: timeline.hidden })}
        </Text>
      )}
    </div>
  );
}
