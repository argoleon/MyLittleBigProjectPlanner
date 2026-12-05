/**
 * The Gantt's time axis (specification §7, L12-US01): planning dates as
 * day numbers, the four scales, the ticks of the two header rows and the
 * range a timeline covers.
 *
 * Planning dates are local calendar dates, never instants: a day number
 * counts the days from 1970-01-01 by the calendar alone, so no time zone
 * ever moves a ticket to the day before. `Date.UTC` only serves as a
 * calendar here; labels are formatted in UTC for the same reason.
 */

/** A planning date: the days since 1970-01-01, by the calendar alone. */
export type Day = number;

const MS_PER_DAY = 86_400_000;

/** The day number of `iso` (`YYYY-MM-DD`). */
export function dayOf(iso: string): Day {
  const year = Number(iso.slice(0, 4));
  const month = Number(iso.slice(5, 7));
  const day = Number(iso.slice(8, 10));
  return dayFrom(year, month, day);
}

/** The day number of a calendar date; `month` from 1 to 12 (overflows roll over). */
export function dayFrom(year: number, month: number, day: number): Day {
  return Math.round(Date.UTC(year, month - 1, day) / MS_PER_DAY);
}

/** The calendar date of `day`; `month` from 1 to 12. */
export function partsOf(day: Day): { year: number; month: number; day: number } {
  const date = new Date(day * MS_PER_DAY);
  return { year: date.getUTCFullYear(), month: date.getUTCMonth() + 1, day: date.getUTCDate() };
}

/** `day` as `YYYY-MM-DD`. */
export function isoOf(day: Day): string {
  return new Date(day * MS_PER_DAY).toISOString().slice(0, 10);
}

/** The day of the week of `day`: 0 for Monday to 6 for Sunday (1970-01-01 was a Thursday). */
export function weekdayOf(day: Day): number {
  return (((day + 3) % 7) + 7) % 7;
}

/** The ISO 8601 week of `day`: the year it belongs to and its number (1 to 53). */
export function isoWeekOf(day: Day): { year: number; week: number } {
  // The week belongs to the year of its Thursday.
  const thursday = day - weekdayOf(day) + 3;
  const year = partsOf(thursday).year;
  return { year, week: Math.floor((thursday - dayFrom(year, 1, 1)) / 7) + 1 };
}

/** The units of the time axis. */
export type GanttUnit = 'day' | 'week' | 'month' | 'quarter' | 'year';

/** The first day of the `unit` holding `day` (weeks start on Monday). */
export function startOf(day: Day, unit: GanttUnit): Day {
  if (unit === 'day') return day;
  if (unit === 'week') return day - weekdayOf(day);
  const { year, month } = partsOf(day);
  if (unit === 'month') return dayFrom(year, month, 1);
  if (unit === 'quarter') return dayFrom(year, month - ((month - 1) % 3), 1);
  return dayFrom(year, 1, 1);
}

/**
 * `count` units after `day` (before it when negative). For months and
 * longer, `day` is the first of its month: a later date rolls over a
 * shorter month (31 January plus a month is 3 March).
 */
export function addUnits(day: Day, unit: GanttUnit, count: number): Day {
  if (unit === 'day') return day + count;
  if (unit === 'week') return day + 7 * count;
  const { year, month, day: date } = partsOf(day);
  const months = unit === 'month' ? count : unit === 'quarter' ? 3 * count : 12 * count;
  return dayFrom(year, month + months, date);
}

/** The scales of the Gantt. */
export type GanttScale = 'day' | 'week' | 'month' | 'quarter';

export const GANTT_SCALES: readonly GanttScale[] = ['day', 'week', 'month', 'quarter'];

/** What each header row of a scale counts: the lower row in columns, the upper one in groups of them. */
export const SCALE_UNITS: Readonly<
  Record<GanttScale, { readonly lower: GanttUnit; readonly upper: GanttUnit }>
> = {
  day: { lower: 'day', upper: 'month' },
  week: { lower: 'week', upper: 'month' },
  month: { lower: 'month', upper: 'year' },
  quarter: { lower: 'quarter', upper: 'year' },
};

/**
 * The width of a day at `scale`, in CSS pixels: a day keeps one width at a
 * scale, so that a date and its position map linearly. The week scale
 * follows the `--app-gantt-week-width` token (`weekWidth`); a month is
 * about 120 px wide, a quarter about 137 px.
 */
export function dayWidth(scale: GanttScale, weekWidth: number): number {
  switch (scale) {
    case 'day':
      return 32;
    case 'week':
      return weekWidth / 7;
    case 'month':
      return 4;
    case 'quarter':
      return 1.5;
  }
}

/** A column of a header row: the days from `start` to `end` excluded. */
export interface GanttTick {
  readonly unit: GanttUnit;
  readonly start: Day;
  readonly end: Day;
}

/** The ticks of `unit` covering the days `first` to `last` (included), the first one starting before them if needed. */
export function ganttTicks(unit: GanttUnit, first: Day, last: Day): GanttTick[] {
  const result: GanttTick[] = [];
  for (let start = startOf(first, unit); start <= last;) {
    const end = addUnits(start, unit, 1);
    result.push({ unit, start, end });
    start = end;
  }
  return result;
}

/** How the header labels read, in the reader's language. */
export interface GanttFormat {
  /** A day of the lower row: its day of the month. */
  day(day: Day): string;
  /** A week of the lower row, by its ISO number (`W45`, `S45`). */
  week(week: number): string;
  /** A month: short in the lower row, with its year in the upper one. */
  month(day: Day, withYear: boolean): string;
  /** A quarter of the lower row (`Q1`, `T1`). */
  quarter(quarter: number): string;
  /** A year of the upper row. */
  year(year: number): string;
}

/**
 * A format in `locale`, with the week and quarter labels of the
 * interface's language (`(n) => 'W' + n`).
 */
export function ganttFormat(
  locale: string,
  labels: {
    readonly week: (week: number) => string;
    readonly quarter: (quarter: number) => string;
  },
): GanttFormat {
  const short = new Intl.DateTimeFormat(locale, { month: 'short', timeZone: 'UTC' });
  const long = new Intl.DateTimeFormat(locale, {
    month: 'short',
    year: 'numeric',
    timeZone: 'UTC',
  });
  const date = (day: Day) => new Date(day * MS_PER_DAY);
  return {
    day: (day) => String(partsOf(day).day),
    week: labels.week,
    month: (day, withYear) => (withYear ? long : short).format(date(day)),
    quarter: labels.quarter,
    year: (year) => String(year),
  };
}

/** The label of `tick`, in the upper row or the lower one. */
export function tickLabel(tick: GanttTick, format: GanttFormat, upper: boolean): string {
  switch (tick.unit) {
    case 'day':
      return format.day(tick.start);
    case 'week':
      return format.week(isoWeekOf(tick.start).week);
    case 'month':
      return format.month(tick.start, upper);
    case 'quarter':
      return format.quarter(Math.floor((partsOf(tick.start).month - 1) / 3) + 1);
    case 'year':
      return format.year(partsOf(tick.start).year);
  }
}

/** The dates of a row: either may be missing. */
export interface GanttDates {
  readonly start: Day | null;
  readonly end: Day | null;
}

/**
 * The days a timeline covers at `scale`, from `start` to `end` excluded:
 * every dated row and today, one lower unit before and two after, aligned
 * on the upper unit so that the header starts on a whole month or year.
 */
export function timelineRange(
  rows: readonly GanttDates[],
  today: Day,
  scale: GanttScale,
): { start: Day; end: Day } {
  let first = today;
  let last = today;
  for (const row of rows) {
    const start = row.start ?? row.end;
    const end = row.end ?? row.start;
    if (start !== null && start < first) first = start;
    if (end !== null && end > last) last = end;
  }
  const { lower, upper } = SCALE_UNITS[scale];
  return {
    start: startOf(addUnits(startOf(first, lower), lower, -1), upper),
    end: addUnits(startOf(last, lower), lower, 3),
  };
}
