import { useCallback, useEffect, useRef, useState } from "react";
import { Ellipsis } from "lucide-react";
import { useCore, useQuery } from "../../core/data/hooks.ts";
import { Button, ConfirmDialog, IconButton, InlineError, Menu, Spinner, type MenuItem } from "../../core/designsystem/index.ts";
import { DetailBar, DetailColumn } from "../../core/designsystem/list-detail.tsx";
import { LEARNING_INTENTS, type LearningSessionValue, type MasteryModeValue, type MasteryPathValue } from "../../../shared/protocol/learning.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { PathPane } from "./mastery-path.tsx";
import { LearningSplit } from "./split.tsx";
import { TutorPane } from "./tutor.tsx";
import "./mastery.css";

export function MasteryDetail(props: { id: string; active: boolean; revision: number; onDeleted: () => void }) {
  const { id, active } = props;
  const core = useCore();
  const query = useQuery<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id }, [props.revision, active]);
  const kept = useRef<MasteryPathValue | undefined>(undefined);
  if (query.data !== undefined) kept.current = query.data;
  const value = query.data ?? kept.current;

  const [opened, setOpened] = useState<string | undefined>(undefined);
  const [dropped, setDropped] = useState<string | undefined>(undefined);
  const [ended, setEnded] = useState<string | undefined>(undefined);
  const [opening, setOpening] = useState(false);
  const [tutorError, setTutorError] = useState<string | undefined>(undefined);
  const [confirming, setConfirming] = useState(false);
  const [failure, setFailure] = useState<string | undefined>(undefined);
  const busy = useRef(false);
  const started = useRef(false);

  const openSession = (options: { mode?: MasteryModeValue; fresh?: boolean; advance?: boolean } = {}) => {
    if (busy.current) return;
    busy.current = true;
    setOpening(true);
    setTutorError(undefined);
    core.intent<LearningSessionValue>(LEARNING_INTENTS.masterySession, { id, ...options }).then(
      (session) => setOpened(session.sessionID),
      (error: unknown) => setTutorError(errorMessage(error)),
    ).finally(() => {
      busy.current = false;
      setOpening(false);
    });
  };
  const opener = useRef(openSession);
  opener.current = openSession;

  const untouched = value !== undefined && value.conversations.length === 0 && value.modules.length === 0;
  useEffect(() => {
    if (!untouched || !active || started.current) return;
    started.current = true;
    opener.current();
  }, [untouched, active]);

  const remove = () => {
    setFailure(undefined);
    core.intent(LEARNING_INTENTS.masteryDelete, { id }).then(props.onDeleted, (error: unknown) => setFailure(errorMessage(error)));
  };

  const live = value?.conversations.find((conversation) => conversation.liveSessionID !== undefined)?.liveSessionID;
  const succeeded = opened !== undefined && opened === ended && live !== undefined && live !== opened;
  const sessionID = (succeeded ? undefined : opened) ?? (live !== dropped ? live : undefined);
  const refetch = query.refetch;
  const onEnded = useCallback((session: string) => {
    setEnded(session);
    refetch();
  }, [refetch]);
  const restart = () => {
    setDropped(sessionID);
    setOpened(undefined);
    openSession();
  };
  const advance = (mode?: MasteryModeValue) => openSession({ ...(mode === undefined ? {} : { mode }), advance: true });
  const items: MenuItem[] = [
    { label: t("New conversation"), onSelect: () => openSession({ fresh: true }), disabled: opening },
    { label: t("Start a review conversation"), onSelect: () => openSession({ mode: "review" }), disabled: opening },
    { label: t("Rebuild the path"), onSelect: () => openSession({ mode: "outline" }), disabled: opening },
    { label: t("Delete path…"), onSelect: () => setConfirming(true), danger: true, divider: true },
  ];

  return (
    <DetailColumn
      className="learning-detail"
      bar={(
        <DetailBar actions={<Menu align="right" items={items} trigger={(toggle) => <IconButton label={t("Path actions")} onClick={toggle}><Ellipsis size={16} /></IconButton>} />}>
          <span className="ln-detail-title" title={value?.title}>{value?.title}</span>
        </DetailBar>
      )}
    >
      {value === undefined ? (
        <div className="ln-note lm-wait">
          {query.error !== undefined ? <InlineError message={query.error} onRetry={query.refetch} /> : <Spinner size={18} />}
          {failure !== undefined && <InlineError message={failure} onDismiss={() => setFailure(undefined)} />}
        </div>
      ) : (
        <LearningSplit
          main={(
            <PathPane
              id={id} value={value} active={active} error={query.error} onRetry={query.refetch}
              failure={failure} onDismissFailure={() => setFailure(undefined)}
              session={sessionID !== undefined} opening={opening} onOpen={openSession} onAdvance={advance}
            />
          )}
          side={(
            <TutorPane
              kind="mastery" id={id} tutor={value.tutor} onRestart={restart} onEnded={onEnded}
              sessionID={sessionID} place={value.title} active={active} opening={opening} error={tutorError}
              title={t("Start with the tutor")}
              hint={value.modules.length === 0
                ? t("The tutor asks about your level and builds the path with you.")
                : t("The tutor teaches the next point and checks it with a question.")}
              openLabel={value.conversations.length === 0 ? t("Start") : t("Continue learning")}
              onOpen={() => openSession()}
            >
              {value.due > 0 && <Button variant="ghost" disabled={opening} onClick={() => openSession({ mode: "review" })}>{t("Start review")}</Button>}
            </TutorPane>
          )}
        />
      )}
      <ConfirmDialog
        open={confirming} danger title={t("Delete this mastery path?")} confirmLabel={t("Delete")}
        message={t("The path, its progress and its tutor conversations are deleted. You can't undo this.")}
        onConfirm={remove} onClose={() => setConfirming(false)}
      />
    </DetailColumn>
  );
}
