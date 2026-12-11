import { useEffect, useMemo, useRef, useState } from "react";
import { Chip, InlineError, Tabs, cn, useNow } from "../../core/designsystem/index.ts";
import { Skeleton, Text } from "../../core/designsystem/ui/index.ts";
import type { MasteryModeValue, MasteryPathValue } from "../../../shared/protocol/learning.ts";
import { t } from "../../../shared/i18n.ts";
import { NextCard } from "./mastery-next.tsx";
import { isMastered, percentText, reveal } from "./mastery-parts.tsx";
import { PointRow } from "./mastery-point.tsx";
import { PathProfile } from "./mastery-profile.tsx";
import { PathProgress } from "./mastery-progress.tsx";
import { QuestionCard } from "./mastery-question.tsx";
import { Confetti, ProgressRing, riseStyle, useFresh } from "./motion.tsx";

type PathTab = "map" | "progress" | "profile";

const TABS: readonly { value: PathTab; label: string }[] = [
  { value: "map", label: t({ message: "Map", context: "mastery-tab" }) },
  { value: "progress", label: t({ message: "Progress", context: "mastery-tab" }) },
  { value: "profile", label: t({ message: "Profile", context: "mastery-tab" }) },
];
const STICKY_LEAD = 56;
const QUESTION_FLASH = "question";
const SKELETON_TITLES = ["34%", "46%", "28%"] as const;

export function PathPane(props: {
  id: string;
  value: MasteryPathValue;
  active: boolean;
  error: string | undefined;
  onRetry: () => void;
  failure: string | undefined;
  onDismissFailure: () => void;
  session: boolean;
  opening: boolean;
  onOpen: (options?: { mode?: MasteryModeValue; fresh?: boolean }) => void;
  onAdvance: (mode?: MasteryModeValue) => void;
}) {
  const { value, active } = props;
  const [tab, setTab] = useState<PathTab>("map");
  const [switched, setSwitched] = useState(false);
  const [flash, setFlash] = useState<string | undefined>(undefined);
  const now = useNow(active);
  const scroller = useRef<HTMLDivElement>(null);
  const card = useRef<HTMLDivElement>(null);

  const mastered = useMemo(() => value.modules.flatMap((module) => module.points).filter(isMastered).map((point) => point.id), [value.modules]);
  const fresh = useFresh(mastered, props.id);
  const [fire, setFire] = useState(0);
  useEffect(() => {
    if (fresh.size > 0) setFire((count) => count + 1);
  }, [fresh]);

  const nextID = value.pending === undefined ? value.next.pointID : undefined;
  const revealed = useRef(false);
  useEffect(() => {
    if (revealed.current || !active) return;
    revealed.current = true;
    const box = scroller.current;
    if (box === null || nextID === undefined) return;
    const row = box.querySelector<HTMLElement>(`[data-point="${CSS.escape(nextID)}"]`);
    if (row !== null && reveal(box, row, "edge", STICKY_LEAD)) setFlash(nextID);
  }, [active, nextID]);

  const show = (next: PathTab) => {
    if (next === tab) return;
    setTab(next);
    setSwitched(true);
  };
  const toTutor = (mode?: MasteryModeValue) => {
    props.onAdvance(mode);
  };
  const toQuestion = () => {
    const box = scroller.current;
    if (box !== null && card.current !== null) reveal(box, card.current, "center", 0);
    setFlash(QUESTION_FLASH);
  };
  const endFlash = () => setFlash(undefined);

  const building = value.modules.length === 0
    && (value.conversations.length > 0 || ((value.next.action === "intake" || value.next.action === "outline") && (props.session || props.opening)));
  const panel = (name: PathTab) => ({
    role: "tabpanel", "aria-label": TABS.find((option) => option.value === name)?.label, hidden: tab !== name,
    className: cn("lm-tab", switched && tab === name && "ln-swap"),
  } as const);

  return (
    <div className="lm-pane">
      <Confetti fire={fire} />
      <div ref={scroller} className="lm-path">
        <div className="lm-path-body">
          {props.failure !== undefined && <InlineError message={props.failure} onDismiss={props.onDismissFailure} />}
          {props.error !== undefined && <InlineError message={props.error} onRetry={props.onRetry} />}
          <PathHead value={value} />
          <NextCard
            value={value} session={props.session} opening={props.opening}
            onTutor={toTutor} onQuestion={toQuestion} onFresh={() => props.onOpen({ fresh: true })}
          />
          <QuestionCard
            id={props.id} pending={value.pending} awaitingGrade={value.awaitingGrade}
            cardRef={card} flash={flash === QUESTION_FLASH} onFlashEnd={endFlash}
          />
          <div className="lm-tabs">
            <div className="lm-tabbar"><Tabs id="learning-mastery" options={TABS} value={tab} onChange={show} /></div>
            <div {...panel("map")}>
              <PathMap id={props.id} value={value} now={now} fresh={fresh} flash={flash} onFlashEnd={endFlash} building={building} />
            </div>
            <div {...panel("progress")}><PathProgress value={value} now={now} /></div>
            <div {...panel("profile")}><PathProfile id={props.id} value={value} /></div>
          </div>
        </div>
      </div>
    </div>
  );
}

function PathHead(props: { value: MasteryPathValue }) {
  const { value } = props;
  const ratio = value.points === 0 ? 0 : value.mastered / value.points;
  const goal = value.goal.trim() === value.title.trim() ? "" : value.goal.trim();
  return (
    <header className="lm-head">
      <ProgressRing value={ratio} size={48} stroke={4} label={t("Mastery progress")}>{percentText(ratio)}</ProgressRing>
      <div className="lm-head-main">
        <h2 className="lm-head-title" title={value.title}>{value.title}</h2>
        <div className="lm-head-line">
          <span className="lm-head-count">
            {value.points === 0
              ? t("No knowledge points yet.")
              : t("{mastered} of {points, plural, one {# knowledge point} other {# knowledge points}} mastered", { mastered: value.mastered, points: value.points })}
          </span>
          {value.due > 0 && <Chip role="yellow">{t("{n} due", { n: value.due })}</Chip>}
        </div>
        {goal !== "" && <p className="lm-head-goal selectable" title={goal}>{goal}</p>}
      </div>
    </header>
  );
}

function PathMap(props: {
  id: string;
  value: MasteryPathValue;
  now: number;
  fresh: ReadonlySet<string>;
  flash: string | undefined;
  onFlashEnd: () => void;
  building: boolean;
}) {
  const { value } = props;
  const [opened, setOpened] = useState<readonly string[]>([]);
  const toggle = (id: string) => setOpened((current) => (current.includes(id) ? current.filter((each) => each !== id) : [...current, id]));
  const titles = useMemo(
    () => new Map(value.modules.flatMap((module) => module.points).map((point) => [point.id, point.title])),
    [value.modules],
  );

  if (value.modules.length === 0) {
    if (!props.building) {
      return <Text as="p" color="secondary" className="lm-text">{t("Modules and knowledge points appear here once the tutor builds the path.")}</Text>;
    }
    return (
      <div className="lm-building" role="status">
        <div className="lm-building-line">
          <span className="ln-live-dot" aria-hidden />
          <Text type="label" color="secondary">{t("The tutor is building the path.")}</Text>
        </div>
        {SKELETON_TITLES.map((width, group) => (
          <div key={width} className="lm-building-group" aria-hidden>
            <Skeleton width={width} height={16} index={group} />
            <Skeleton height={32} radius={4} index={group} />
            <Skeleton height={32} radius={4} index={group} />
          </div>
        ))}
      </div>
    );
  }

  let order = 0;
  return (
    <div className="lm-modules">
      {value.modules.map((module) => {
        const done = module.points.filter(isMastered).length;
        const head = order;
        order += 1;
        return (
          <section key={module.id} className="lm-module" aria-label={module.title}>
            <div className="lm-module-head ln-rise" style={riseStyle(head)}>
              <div className="lm-module-line">
                <Text as="h3" type="label" maxLines={1} className="lm-module-title" title={module.title}>{module.title}</Text>
                <Text type="supporting" color="secondary" hasTabularNumbers className="lm-module-count">
                  {t("{mastered}/{total} mastered", { mastered: done, total: module.points.length })}
                </Text>
              </div>
              {module.objective !== "" && <Text as="p" type="supporting" color="secondary" className="lm-module-objective selectable">{module.objective}</Text>}
            </div>
            <ul className="lm-points">
              {module.points.map((point) => {
                const at = order;
                order += 1;
                return (
                  <li key={point.id} className="ln-rise" style={riseStyle(at)}>
                    <PointRow
                      pathID={props.id} point={point} titles={titles} now={props.now}
                      next={point.id === value.next.pointID} fresh={props.fresh.has(point.id)}
                      flash={props.flash === point.id} onFlashEnd={props.onFlashEnd}
                      open={opened.includes(point.id)} onToggle={() => toggle(point.id)}
                    />
                  </li>
                );
              })}
            </ul>
          </section>
        );
      })}
    </div>
  );
}
