import { useEffect, useRef, useState, type HTMLAttributes, type KeyboardEvent } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { cn } from "../cn.ts";
import { IconButton } from "./button.tsx";
import { dateFormatter, t } from "../../../../shared/i18n.ts";

export type ISODateString = `${number}${number}${number}${number}-${number}${number}-${number}${number}`;

type WeekdayName = "sun" | "mon" | "tue" | "wed" | "thu" | "fri" | "sat";
const WEEKDAY_NAMES: readonly WeekdayName[] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
const SHORT = [t("Su"), t("Mo"), t("Tu"), t("We"), t("Th"), t("Fr"), t("Sa")] as const;
const LONG = [
  t("Sunday"), t("Monday"), t("Tuesday"), t("Wednesday"),
  t("Thursday"), t("Friday"), t("Saturday"),
] as const;
const MONTH_TITLE = dateFormatter({ month: "long", year: "numeric" });
const FULL_DATE = dateFormatter({ weekday: "long", month: "long", day: "numeric", year: "numeric" });

function parse(value: string): Date {
  const [year, month, day] = value.split("-").map(Number);
  return new Date(year ?? 1970, (month ?? 1) - 1, day ?? 1, 12);
}
function stamp(date: Date): ISODateString {
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${String(date.getFullYear()).padStart(4, "0")}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}` as ISODateString;
}
function addDays(date: Date, days: number): Date {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate() + days, 12);
}
function addMonths(date: Date, months: number): Date {
  const first = new Date(date.getFullYear(), date.getMonth() + months, 1, 12);
  const last = new Date(first.getFullYear(), first.getMonth() + 1, 0, 12).getDate();
  return new Date(first.getFullYear(), first.getMonth(), Math.min(date.getDate(), last), 12);
}
function sameMonth(a: Date, b: Date): boolean {
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth();
}

export type CalendarProps = Omit<HTMLAttributes<HTMLDivElement>, "onChange" | "defaultValue"> & {
  mode?: "single";
  value?: ISODateString | null;
  onChange?: (date: ISODateString) => void;
  weekStartsOn?: 0 | 1 | 2 | 3 | 4 | 5 | 6 | WeekdayName;
  hasOutsideDays?: boolean;
  focusDate?: ISODateString;
};

export function Calendar(props: CalendarProps) {
  const { mode: _mode, value, onChange, weekStartsOn = 0, hasOutsideDays = true, focusDate, className, ...rest } = props;
  const weekStart = typeof weekStartsOn === "number" ? weekStartsOn : WEEKDAY_NAMES.indexOf(weekStartsOn);
  const [own, setOwn] = useState<ISODateString | null>(null);
  const selected = value === undefined ? own : value;
  const today = stamp(new Date());
  const [view, setView] = useState(() => parse(focusDate ?? selected ?? today));
  useEffect(() => { if (focusDate !== undefined) setView(parse(focusDate)); }, [focusDate]);
  const [focused, setFocused] = useState<ISODateString | undefined>(undefined);
  const grid = useRef<HTMLDivElement>(null);
  const moved = useRef(false);

  const first = new Date(view.getFullYear(), view.getMonth(), 1, 12);
  const start = addDays(first, -((first.getDay() - weekStart + 7) % 7));
  const days = Array.from({ length: 42 }, (_, index) => addDays(start, index));
  const inView = (date: string | null | undefined): date is ISODateString => date !== null && date !== undefined && sameMonth(parse(date), view);
  const tabbable = inView(focused) ? focused : inView(selected) ? selected : inView(today) ? today : stamp(first);

  useEffect(() => {
    if (!moved.current) return;
    moved.current = false;
    grid.current?.querySelector<HTMLButtonElement>(`button[data-date="${tabbable}"]`)?.focus();
  });

  const pick = (date: ISODateString) => {
    if (!sameMonth(parse(date), view)) setView(parse(date));
    setFocused(date);
    if (value === undefined) setOwn(date);
    onChange?.(date);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const from = parse(tabbable);
    const offset = (from.getDay() - weekStart + 7) % 7;
    const steps: Record<string, () => Date> = {
      ArrowLeft: () => addDays(from, -1),
      ArrowRight: () => addDays(from, 1),
      ArrowUp: () => addDays(from, -7),
      ArrowDown: () => addDays(from, 7),
      Home: () => addDays(from, -offset),
      End: () => addDays(from, 6 - offset),
      PageUp: () => addMonths(from, event.shiftKey ? -12 : -1),
      PageDown: () => addMonths(from, event.shiftKey ? 12 : 1),
    };
    const step = steps[event.key];
    if (step === undefined || event.altKey || event.ctrlKey || event.metaKey) return;
    event.preventDefault();
    const next = step();
    if (!sameMonth(next, view)) setView(next);
    setFocused(stamp(next));
    moved.current = true;
  };

  const turn = (months: number) => {
    setView((current) => addMonths(new Date(current.getFullYear(), current.getMonth(), 1, 12), months));
    setFocused(undefined);
  };

  const title = MONTH_TITLE.format(view);
  const order = Array.from({ length: 7 }, (_, index) => (weekStart + index) % 7);
  return (
    <div {...rest} className={cn("flex w-max flex-col gap-1", className)}>
      <div className="flex items-center justify-between gap-2">
        <span className="ps-2 text-body font-semibold text-ink tabular-nums" aria-live="polite">{title}</span>
        <div className="flex items-center gap-0.5">
          <IconButton size="sm" label={t("Previous month")} icon={<ChevronLeft size={16} />} onClick={() => turn(-1)} />
          <IconButton size="sm" label={t("Next month")} icon={<ChevronRight size={16} />} onClick={() => turn(1)} />
        </div>
      </div>
      <div ref={grid} role="grid" aria-label={title} onKeyDown={onKeyDown} className="flex flex-col">
        <div role="row" className="grid grid-cols-7">
          {order.map((day) => (
            <div key={day} role="columnheader" aria-label={LONG[day]} className="flex h-7 w-9 items-center justify-center text-meta text-ink-tertiary">
              {SHORT[day]}
            </div>
          ))}
        </div>
        {Array.from({ length: 6 }, (_, week) => (
          <div key={week} role="row" className="grid grid-cols-7">
            {days.slice(week * 7, week * 7 + 7).map((date) => {
              const iso = stamp(date);
              const outside = !sameMonth(date, view);
              const isSelected = iso === selected;
              const isToday = iso === today;
              if (outside && !hasOutsideDays) return <div key={iso} role="gridcell" className="h-9 w-9" />;
              return (
                <div key={iso} role="gridcell" aria-selected={isSelected || undefined} className="flex h-9 w-9 items-center justify-center">
                  <button
                    type="button" data-date={iso} tabIndex={iso === tabbable ? 0 : -1}
                    aria-label={FULL_DATE.format(date)}
                    aria-current={isToday ? "date" : undefined}
                    onClick={() => pick(iso)} onFocus={() => setFocused(iso)}
                    className={cn(
                      "flex size-8 items-center justify-center rounded-full text-body tabular-nums",
                      outside ? "text-ink-tertiary" : "text-ink",
                      isToday && "font-semibold inset-ring-1 inset-ring-hairline",
                      isSelected ? "bg-ink text-app" : "hover:bg-hover",
                    )}
                  >
                    {date.getDate()}
                  </button>
                </div>
              );
            })}
          </div>
        ))}
      </div>
    </div>
  );
}
