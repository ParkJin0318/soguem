import {
  Button as GroupButton, ButtonGroup, Calendar, Heading, IconButton as GroupIconButton, Link, Popover, Text, type ISODateString,
} from "../../core/designsystem/ui/index.ts";
import { Button, cn, CopyButton, Empty, IconButton, InlineError, PageHeader, Rise, Spinner, useFresh } from "../../core/designsystem/index.ts";
import { ListColumn } from "../../core/designsystem/list-detail.tsx";
import { useEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from "react";
import {
  AlignLeft, CalendarSearch, ChevronLeft, ChevronRight, Clock, Link as LinkIcon, Lock, MapPin, RefreshCw, Repeat, Video,
} from "lucide-react";
import {
  OVERVIEW_INTENTS, OVERVIEW_TOPICS,
  type CalendarDayValue, type CalendarOccurrenceValue, type CalendarValue, type CalendarWeekValue,
} from "../../../shared/protocol/overview.ts";
import { useConnectionStatus, useCore, useIntent, useQuery, useTopic } from "../../core/data/hooks.ts";
import { navigate, openExternal } from "../../core/ui/nav.ts";
import { calendarFixtureRequested } from "./fixture-route.ts";
import "./calendar.css";
import { localDayStamp } from "../../../shared/time-text.ts";
import { t } from "../../../shared/i18n.ts";

export function CalendarView(props: { active: boolean }) {
  const { active } = props;
  const core = useCore();
  const status = useConnectionStatus();
  const calendar = useTopic<CalendarValue>(OVERVIEW_TOPICS.calendar);
  const reload = useIntent(OVERVIEW_INTENTS.calendarLoad, "overview.calendar.load");
  useEffect(() => {
    if (calendarFixtureRequested()) void import("./dev-fixture.ts").then((fixture) => fixture.install(core));
  }, [core]);
  const [anchor, setAnchor] = useState(() => new Date().toISOString());
  const [direction, setDirection] = useState(0);
  const [opened, setOpened] = useState<{ occurrence: CalendarOccurrenceValue; card: HTMLElement } | undefined>(undefined);
  const openedCard = useMemo(() => ({ current: opened?.card ?? null }) as RefObject<HTMLElement>, [opened?.card]);

  useEffect(() => {
    if (active && status === "open") void core.intent(OVERVIEW_INTENTS.calendarLoad, {}).catch(() => {});
  }, [core, active, status]);
  useEffect(() => {
    if (!active) setOpened(undefined);
  }, [active]);

  const query = useQuery<CalendarWeekValue>(OVERVIEW_INTENTS.calendarWeek, { anchor }, [calendar?.revision, active]);
  const kept = useRef<CalendarWeekValue | undefined>(undefined);
  if (query.data) kept.current = query.data;
  const week = query.data ?? kept.current;

  const loading = calendar?.state === "loading";
  const move = (to: string | undefined, by: number) => {
    if (!to) return;
    setOpened(undefined);
    setDirection(by);
    setAnchor(to);
  };
  const refresh = () => { void reload.run({ force: true }).catch(() => {}); };

  return (
    <ListColumn className="cal">
      <PageHeader
        title={t("Calendar")} divider={false} {...(week === undefined ? {} : { subtitle: <span className="cal-range">{week.rangeLabel}</span> })}
      >
        <ButtonGroup label={t("Move by week")} size="sm">
          <GroupIconButton
            label={t("Previous week")} tooltip={t("Previous week")} variant="secondary" size="sm" icon={<ChevronLeft size={16} />} isDisabled={!week}
            onClick={() => move(week?.previousAnchor, -1)}
          />
          <GroupButton label={t("Today")} variant="secondary" size="sm" onClick={() => move(new Date().toISOString(), 0)} />
          <GroupIconButton
            label={t("Next week")} tooltip={t("Next week")} variant="secondary" size="sm" icon={<ChevronRight size={16} />} isDisabled={!week}
            onClick={() => move(week?.nextAnchor, 1)}
          />
        </ButtonGroup>
        <DateJump week={week} onPick={(anchor, by) => move(anchor, by)} />
        <Button size="sm" variant="ghost" pending={loading || reload.pending} onClick={refresh}><RefreshCw size={16} />{t("Refresh events")}</Button>
      </PageHeader>

      {calendar?.state === "failed" && (
        <div className="cal-notice"><InlineError message={calendar.message ?? ""} onRetry={refresh} /></div>
      )}

      {week?.hasSchedule
        ? (
          <WeekGrid
            week={week} direction={direction} openedKey={opened?.occurrence.key}
            onOpen={(occurrence, card) => setOpened({ occurrence, card })}
          />
        )
        : calendar?.state === "unconfigured"
          ? (
            <Empty title={t("No calendar connected.")} hint={t("Enter your calendar's ICS address in Settings.")}>
              <Button onClick={() => navigate("settings", { pageID: "calendar" })}>{t("Open settings")}</Button>
            </Empty>
          )
          : <div className="cal-empty">{calendar?.state !== "failed" && <Spinner size={18} />}</div>}

      {opened && (
        <Popover
          key={opened.occurrence.key} anchorRef={openedCard} isOpen onOpenChange={(open) => { if (!open) setOpened(undefined); }}
          placement="end" alignment="start" width={DETAIL_WIDTH} padding={5} label={opened.occurrence.title}
          content={<EventDetail occurrence={opened.occurrence} />}
        />
      )}
    </ListColumn>
  );
}

function WeekGrid(props: {
  week: CalendarWeekValue; direction: number; openedKey: string | undefined;
  onOpen: (occurrence: CalendarOccurrenceValue, card: HTMLElement) => void;
}) {
  const { week } = props;
  const key = week.days[0]?.date ?? "week";
  const enter = useWeekEntry(key, props.direction);
  const fresh = useFresh(week.days.flatMap((day) => day.occurrences.map((occurrence) => occurrence.key)), key);
  return (
    <div className="cal-grid">
      <div className="cal-schedule">
          <div key={key} className="cal-week" data-enter={enter}>
            <div className="cal-head">
              {week.days.map((day) => <DayHeader key={day.date} day={day} />)}
            </div>
            <div className="cal-rule" />
            <div className="cal-columns scroll">
              {week.days.map((day) => (
                <Rise key={day.date} className="cal-column" data-today={day.isToday}>
                  {day.occurrences.map((occurrence) => (
                    <button
                      key={occurrence.key} type="button" className={cn("cal-card ui-lift", fresh.has(occurrence.key) && "ui-flash")} data-tentative={occurrence.isTentative} data-private={occurrence.isPrivate}
                      aria-haspopup="dialog" aria-expanded={props.openedKey === occurrence.key}
                      onClick={(event) => props.onOpen(occurrence, event.currentTarget)}
                    >
                      <span className="cal-card-time">
                        {occurrence.timeLabel}
                        {occurrence.isPrivate ? <Lock size={12} /> : occurrence.isRecurring ? <Repeat size={12} /> : null}
                      </span>
                      <span className="cal-card-title">{occurrence.title}</span>
                    </button>
                  ))}
                </Rise>
              ))}
            </div>
          </div>
      </div>
    </div>
  );
}

type WeekEntry = "next" | "previous" | "jump";

function useWeekEntry(key: string, direction: number): WeekEntry | undefined {
  const first = useRef(key);
  const moved = useRef(false);
  if (first.current !== key) moved.current = true;
  if (!moved.current) return undefined;
  return direction > 0 ? "next" : direction < 0 ? "previous" : "jump";
}

function localDate(iso: string): ISODateString {
  return localDayStamp(new Date(iso)) as ISODateString;
}

function DateJump(props: { week: CalendarWeekValue | undefined; onPick: (anchor: string, by: number) => void }) {
  const trigger = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const first = props.week?.days[0]?.date;
  const last = props.week?.days[props.week.days.length - 1]?.date;
  const pick = (date: string) => {
    setOpen(false);
    const anchor = new Date(`${date}T12:00:00`).toISOString();
    const by = first !== undefined && date < localDate(first) ? -1 : last !== undefined && date > localDate(last) ? 1 : 0;
    props.onPick(anchor, by);
  };
  return (
    <>
      <IconButton
        ref={trigger} label={t("Go to date")} disabled={props.week === undefined} aria-haspopup="dialog" aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
      >
        <CalendarSearch size={16} />
      </IconButton>
      {open && (
        <Popover
          anchorRef={trigger as RefObject<HTMLElement>} isOpen onOpenChange={setOpen} placement="below" alignment="end" padding={3} label={t("Go to date")}
          content={(
            <Calendar
              mode="single" value={null} weekStartsOn="sun" hasOutsideDays
              {...(first === undefined ? {} : { focusDate: localDate(first) })}
              onChange={(date) => pick(date)}
            />
          )}
        />
      )}
    </>
  );
}

function DayHeader(props: { day: CalendarDayValue }) {
  const { day } = props;
  return (
    <div className="cal-day-head" data-tone={day.tone} data-today={day.isToday}>
      {day.isToday
        ? <span className="cal-today">{day.dayNumber}</span>
        : <span className="cal-day-number">{day.dayNumber}</span>}
      <span>{day.weekdaySymbol}</span>
      <span className="spacer" />
      {day.holidayName && <span className="truncate cal-holiday">{day.holidayName}</span>}
    </div>
  );
}

const DETAIL_WIDTH = 440;

function EventDetail(props: { occurrence: CalendarOccurrenceValue }) {
  const { occurrence } = props;
  const url = occurrence.meetingURL;
  return (
    <div className="cal-detail">
      <Heading level={3} className="cal-detail-title selectable">{occurrence.title}</Heading>
      {occurrence.isPrivate && <Text type="supporting" color="secondary" className="cal-detail-flag"><Lock size={12} />{t("This is a private event.")}</Text>}
      {occurrence.isTentative && <Text type="supporting" color="secondary">{t("Tentative")}</Text>}
      <DetailRow icon={<Clock size={16} />}>{occurrence.detailTimeLabel}</DetailRow>
      {occurrence.recurrenceSummary && <DetailRow icon={<Repeat size={16} />}>{occurrence.recurrenceSummary}</DetailRow>}
      {url && (
        <DetailRow icon={<Video size={16} />}>
          <div className="cal-detail-meeting">
            <div><Button size="sm" variant="primary" onClick={() => openExternal(url)}>{t("Join video call")}</Button></div>
            <div className="cal-detail-url">
              <LinkIcon size={12} className="cal-faint" />
              <span className="truncate selectable">{url}</span>
              <CopyButton text={url} />
            </div>
          </div>
        </DetailRow>
      )}
      {occurrence.location !== "" && <DetailRow icon={<MapPin size={16} />}><span className="selectable">{occurrence.location}</span></DetailRow>}
      {occurrence.notes.length > 0 && (
        <DetailRow icon={<AlignLeft size={16} />}>
          <div className="cal-notes selectable">
            {occurrence.notes.map((run, index) => (
              run.link
                ? <Link key={index} href={run.link} onClick={(event) => { event.preventDefault(); openExternal(run.link!); }}>{run.text}</Link>
                : <span key={index}>{run.text}</span>
            ))}
          </div>
        </DetailRow>
      )}
    </div>
  );
}

function DetailRow(props: { icon: ReactNode; children: ReactNode }) {
  return (
    <div className="cal-detail-row">
      <span className="cal-detail-icon">{props.icon}</span>
      <div className="cal-detail-body">{props.children}</div>
    </div>
  );
}
