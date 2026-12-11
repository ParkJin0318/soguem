import { useState } from "react";
import { useTopic } from "../../core/data/hooks.ts";
import { DetailColumn, ListColumn, ListDetail } from "../../core/designsystem/list-detail.tsx";
import { LEARNING_TOPICS, type LearningKind, type LearningRevisionValue } from "../../../shared/protocol/learning.ts";
import { t } from "../../../shared/i18n.ts";
import { CreateDetail } from "./create.tsx";
import { Hub } from "./hub.tsx";
import { MasteryDetail } from "./mastery.tsx";
import { PracticeDetail } from "./practice.tsx";
import { ReadingDetail } from "./reading.tsx";
import "./motion.css";
import "./learning.css";

export type LearningPlace =
  | { kind: "practice"; start?: "review" }
  | { kind: "create"; activity?: LearningKind }
  | { kind: "mastery"; id: string }
  | { kind: "reading"; id: string };

const NO_REVISION: LearningRevisionValue = { practice: 0, mastery: 0, reading: 0 };

export function LearningView(props: { active: boolean }) {
  const revision = useTopic<LearningRevisionValue>(LEARNING_TOPICS.revision) ?? NO_REVISION;
  const [place, setPlace] = useState<LearningPlace | undefined>(undefined);
  const [open, setOpen] = useState(false);
  const [entry, setEntry] = useState(0);

  const show = (next: LearningPlace) => {
    setPlace(next);
    setOpen(true);
    setEntry((count) => count + 1);
  };
  const back = () => setOpen(false);
  const gone = () => {
    setOpen(false);
    setPlace(undefined);
  };
  const active = props.active && open;

  return (
    <ListDetail open={open && place !== undefined} onBack={back} backLabel={t("Learning")}>
      <ListColumn className="learning" label={t("Learning")}>
        <Hub active={props.active && !open} revision={revision} onOpen={show} />
      </ListColumn>
      {place === undefined ? <DetailColumn className="learning-detail" />
        : place.kind === "practice" ? <PracticeDetail active={active} revision={revision.practice} {...(place.start !== undefined ? { start: place.start } : {})} />
          : place.kind === "create" ? <CreateDetail active={active} entry={entry} {...(place.activity !== undefined ? { activity: place.activity } : {})} onCreated={show} />
            : place.kind === "mastery" ? <MasteryDetail key={place.id} id={place.id} active={active} revision={revision.mastery} onDeleted={gone} />
              : <ReadingDetail key={place.id} id={place.id} active={active} revision={revision.reading} onDeleted={gone} onOpenMastery={(id) => show({ kind: "mastery", id })} />}
    </ListDetail>
  );
}
