import { memo, useMemo } from "react";
import { Users } from "lucide-react";
import { Card } from "../designsystem/ui/index.ts";
import { SESSIONS_LIVE_TOPIC, type LiveSessionsState } from "../../../shared/protocol/sessions.ts";
import { agentLabel } from "../../../shared/session/agent-protocol.ts";
import { t } from "../../../shared/i18n.ts";
import type { ToolCall } from "../../../shared/session/conversation-model.ts";
import { delegatedTask, delegatedWorkerID } from "../../../shared/session/delegate.ts";
import { firstLineCodePoints } from "../../../shared/strings.ts";
import { useTopic } from "../data/hooks.ts";
import { Button, Spinner, StatusDot } from "../designsystem/index.ts";
import { navigate } from "../ui/nav.ts";
import { useSessionIntent } from "./use-session.ts";

export const WorkerChipRow = memo(function WorkerChipRow(props: { call: ToolCall }) {
  const { call } = props;
  const task = useMemo(() => delegatedTask(call.input), [call.input]);
  const workerID = delegatedWorkerID(call.result);
  const live = useTopic<LiveSessionsState>(SESSIONS_LIVE_TOPIC);
  const intent = useSessionIntent();
  if (call.state === "composing") return <div className="ss-genui-status"><Spinner size={12} /><span>{t("Preparing the task to delegate…")}</span></div>;
  if (task === undefined) return null;
  const worker = workerID === undefined ? undefined : live?.sessions.find((session) => session.id === workerID);
  const agent = worker?.agent ?? task.agent;
  const detail = [
    ...(agent !== undefined ? [agentLabel(agent)] : []),
    ...(task.model !== undefined ? [task.model] : []),
    ...(task.isolation === "worktree" ? ["worktree"] : []),
  ].join(" · ");
  const working = worker !== undefined && worker.isRunning && (worker.phase.kind === "working" || worker.phase.kind === "awaitingDecision");
  return (
    <Card className="ss-task-chip ss-worker-chip" padding={3}>
      <span className="ss-task-chip-icon"><Users size={16} /></span>
      <div className="ss-task-chip-text">
        <span className="ss-task-chip-title">{task.title}</span>
        <span className="caption selectable">{[detail, firstLineCodePoints(task.prompt, 120)].filter((part) => part !== "").join(" — ")}</span>
        {call.state === "failed" && call.result !== undefined && <span className="caption ss-task-chip-error selectable">{firstLineCodePoints(call.result, 240)}</span>}
      </div>
      {call.state === "running" || call.state === "awaitingDecision" ? (
        <span className="caption ss-worker-chip-state"><Spinner size={11} />{call.state === "running" ? t("Starting a worker") : t("Waiting for permission")}</span>
      ) : workerID === undefined ? null : worker === undefined ? (
        <span className="caption">{t("The session was closed")}</span>
      ) : (
        <>
          <span className="caption ss-worker-chip-state">
            {worker.phase.kind === "awaitingDecision" ? <StatusDot role="brand" label={worker.phaseLabel} /> : working ? <StatusDot role="accent" pulse label={worker.phaseLabel} /> : null}
            {worker.phaseLabel}
          </span>
          {working && <Button variant="ghost" onClick={() => void intent("session.interrupt", { id: worker.id }).catch(() => undefined)}>{t({ message: "Stop", context: "worker-chip-row" })}</Button>}
          <Button onClick={() => navigate("session", { sessionID: worker.id })}>{t("View session")}</Button>
        </>
      )}
    </Card>
  );
});
