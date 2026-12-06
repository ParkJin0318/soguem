import { Card } from "../designsystem/ui/index.ts";
import { createContext, memo, useContext, useMemo } from "react";
import { CircleAlert, GitCommitHorizontal } from "lucide-react";
import type { ToolCall } from "../../../shared/session/conversation-model.ts";
import type { SpawnedTask } from "../../../shared/session/spawn-task.ts";
import { wrapUpContent, type TurnAction } from "../../../shared/session/turn-box.ts";
import { t } from "../../../shared/i18n.ts";
import { Button, Spinner } from "../designsystem/index.ts";

export interface TurnBoxActions {
  liveID?: string;
  act(action: TurnAction): void;
  dismissedTasks: ReadonlySet<string>;
  startTask(taskID: string, task: SpawnedTask): Promise<void>;
  compose?: (text: string) => void;
}

export const TurnBoxContext = createContext<TurnBoxActions | undefined>(undefined);

const APP_LABELS = { commit: t("Commit") } as const;

export const WrapUpRow = memo(function WrapUpRow(props: { call: ToolCall }) {
  const { call } = props;
  const box = useMemo(() => wrapUpContent(call.input), [call.input]);
  const actions = useContext(TurnBoxContext);
  if (call.state === "composing") return <div className="ss-genui-status"><Spinner size={12} /><span>{t("Wrapping up…")}</span></div>;
  if (box === undefined) return null;
  const live = actions !== undefined && actions.liveID === call.toolUseID;
  return (
    <Card className="ss-wrapup" padding={4} data-blocked={box.blocked === true || undefined}>
      <p className="ss-wrapup-recap selectable">{box.recap}</p>
      {box.ask !== undefined && (
        <div className="ss-wrapup-ask">
          {box.blocked === true && <CircleAlert size={14} />}
          <span className="selectable">{box.ask}</span>
        </div>
      )}
      {box.actions.length > 0 && (
        <div className="ss-wrapup-actions">
          {box.actions.map((action, index) => (
            <Button
              key={index} variant={index === 0 ? "primary" : undefined} disabled={!live}
              onClick={() => actions?.act(action)}
            >
              {action.kind === "reply" ? action.label : (
                <><GitCommitHorizontal size={13} />{APP_LABELS[action.action]}</>
              )}
            </Button>
          ))}
        </div>
      )}
    </Card>
  );
});
