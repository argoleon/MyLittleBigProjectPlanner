import {
  NonWorkingDayPolicy,
  RecurringSeries,
  RecurringSeriesBody,
  SeriesFrequency,
  SeriesMissedPolicy,
  SeriesSlot,
  SeriesWeekday,
  addDays,
  parseLocalDate,
} from 'ui';

import { durationText } from '../time/time-entry-dialog';

/** The days of the week, Monday first. */
export const WEEKDAYS: readonly SeriesWeekday[] = ['mo', 'tu', 'we', 'th', 'fr', 'sa', 'su'];

/** A Monday: `weekdayDate(day)` gives a date of `day`, to name it in the user's locale. */
const A_MONDAY = '2026-11-09';

/** A local date falling on `day`, to format its name (`localDate: { weekday: 'long' }`). */
export function weekdayDate(day: SeriesWeekday): string {
  return addDays(A_MONDAY, WEEKDAYS.indexOf(day));
}

/** The day of the week of a local date. */
export function weekdayOf(date: string): SeriesWeekday {
  const index = (new Date(`${date}T00:00:00Z`).getUTCDay() + 6) % 7;
  return WEEKDAYS[index];
}

/** The week of the month of a local date: 1 to 4, or -1 (the last) from the 29th. */
export function monthWeekOf(date: string): number {
  const day = parseLocalDate(date)?.day ?? 1;
  return day > 28 ? -1 : Math.ceil(day / 7);
}

/** A fixed time slot of the form (L11-US06): weekly, for one day; otherwise for every occurrence (`all`). */
export type SlotDay = SeriesWeekday | 'all';

/** The times of a slot, `HH:MM`. */
export interface SlotTimes {
  readonly start: string;
  readonly end: string;
}

/** The slot a day starts with. */
export const DEFAULT_SLOT: SlotTimes = { start: '09:00', end: '10:00' };

const TIME = /^([01]\d|2[0-3]):[0-5]\d$/;

/** Whether `times` make a slot: two times of day, the end after the start. */
export function slotValid(times: SlotTimes): boolean {
  return TIME.test(times.start) && TIME.test(times.end) && times.end > times.start;
}

/** The length of a slot in minutes; 0 when it is not one. */
export function slotMinutes(times: SlotTimes): number {
  if (!slotValid(times)) return 0;
  const minutes = (time: string) => Number(time.slice(0, 2)) * 60 + Number(time.slice(3, 5));
  return minutes(times.end) - minutes(times.start);
}

/** How the series ends, as the form asks it. */
export type EndKind = 'never' | 'on' | 'after';

/** How a monthly series picks its day. */
export type MonthlyMode = 'day' | 'weekday';

/** What the form holds. */
export interface SeriesFormValue {
  readonly summary: string;
  readonly typeId: string;
  readonly duration: string;
  readonly frequency: SeriesFrequency;
  readonly interval: number | null;
  /** A local date (`YYYY-MM-DD`); `null` until chosen. */
  readonly startsOn: string | null;
  readonly weekdays: readonly SeriesWeekday[];
  readonly monthlyMode: MonthlyMode;
  readonly end: EndKind;
  readonly endsOn: string | null;
  readonly count: number | null;
  readonly nonWorkingDay: NonWorkingDayPolicy;
  /** What happens to a missed occurrence (L11-US05). */
  readonly missed: SeriesMissedPolicy;
  /** At a fixed time (L11-US06), the slots by day: those of the days the series repeats on are sent. */
  readonly fixedTime: boolean;
  readonly slots: Readonly<Partial<Record<SlotDay, SlotTimes>>>;
  readonly resourceIds: readonly string[];
  readonly exceptions: readonly string[];
}

/** The days the form's slots are for: weekly, the days chosen; otherwise every occurrence. */
export function slotDaysOf(frequency: SeriesFrequency, weekdays: readonly SeriesWeekday[]): SlotDay[] {
  return frequency === 'weekly' ? WEEKDAYS.filter((d) => weekdays.includes(d)) : ['all'];
}

/** The fixed time of the form as the API takes it; `null` without one. */
export function fixedTimeOf(value: SeriesFormValue): SeriesSlot[] | null {
  if (!value.fixedTime) return null;
  return slotDaysOf(value.frequency, value.weekdays).map((day) => ({
    weekday: day === 'all' ? null : day,
    ...(value.slots[day] ?? DEFAULT_SLOT),
  }));
}

/**
 * The recurrence of the form, as the API previews it; `null` while the
 * start is missing. Monthly series fall on the start's day of the month,
 * or on its weekday in the same week of the month.
 */
export function recurrenceOf(value: SeriesFormValue): RecurringSeriesBody | null {
  const start = value.startsOn;
  if (!start || !parseLocalDate(start)) return null;
  const body: RecurringSeriesBody = {
    frequency: value.frequency,
    interval: value.interval ?? 1,
    startsOn: start,
    nonWorkingDay: value.nonWorkingDay,
    resourceIds: [...value.resourceIds],
    exceptions: [...value.exceptions],
  };
  if (value.frequency === 'weekly') body.weekdays = WEEKDAYS.filter((d) => value.weekdays.includes(d));
  if (value.frequency === 'monthly') {
    if (value.monthlyMode === 'day') body.monthDay = parseLocalDate(start)?.day;
    else {
      body.monthWeek = monthWeekOf(start);
      body.monthWeekday = weekdayOf(start);
    }
  }
  if (value.end === 'on' && value.endsOn) body.endsOn = value.endsOn;
  if (value.end === 'after' && value.count !== null) body.count = value.count;
  const fixedTime = fixedTimeOf(value);
  if (fixedTime) body.fixedTime = fixedTime;
  return body;
}

/** The whole series to create; `null` while the start is missing. */
export function bodyOf(value: SeriesFormValue): RecurringSeriesBody | null {
  const recurrence = recurrenceOf(value);
  if (!recurrence) return null;
  // At a fixed time, the slots give the duration.
  const duration = recurrence.fixedTime ? {} : { duration: value.duration.trim() };
  return { ...recurrence, summary: value.summary.trim(), typeId: value.typeId || null, ...duration, missed: value.missed };
}

/** A sentence telling the recurrence of a series: its translation key and parameters. */
export interface Summary {
  readonly textKey: string;
  /** The interval. */
  readonly n: number;
  /** Monthly on a day: the day of the month. */
  readonly day?: number;
  /** Monthly on a weekday: the translation key of its week ("second", "last"). */
  readonly week?: string;
  /** The days, to name in the user's locale after the sentence. */
  readonly weekdays: readonly SeriesWeekday[];
}

/** How `series` repeats, as a sentence ("Every 2 weeks on…", "Monthly on the second…"). */
export function summaryOf(series: RecurringSeries): Summary {
  const n = series.interval;
  const textKey = `recurrence.every.${series.frequency}.${n > 1 ? 'many' : 'one'}`;
  if (series.frequency === 'weekly') {
    return { textKey, n, weekdays: series.weekdays.length > 0 ? series.weekdays : [weekdayOf(series.startsOn)] };
  }
  if (series.frequency === 'monthly' && series.monthWeek !== null && series.monthWeekday) {
    return { textKey: `${textKey}Weekday`, n, week: `recurrence.week.${series.monthWeek}`, weekdays: [series.monthWeekday] };
  }
  if (series.frequency === 'monthly') {
    return { textKey: `${textKey}Day`, n, day: series.monthDay ?? parseLocalDate(series.startsOn)?.day ?? 1, weekdays: [] };
  }
  return { textKey, n, weekdays: [] };
}

/** The form filled with `series`, to change it (L11-US04). */
export function formValueOf(series: RecurringSeries): SeriesFormValue {
  return {
    summary: series.summary,
    typeId: series.typeId,
    duration: durationText(series.durationMinutes),
    frequency: series.frequency,
    interval: series.interval,
    startsOn: series.startsOn,
    weekdays: series.weekdays.length > 0 ? series.weekdays : [weekdayOf(series.startsOn)],
    monthlyMode: series.monthWeek !== null ? 'weekday' : 'day',
    end: series.endsOn ? 'on' : series.count !== null ? 'after' : 'never',
    endsOn: series.endsOn,
    count: series.count,
    nonWorkingDay: series.nonWorkingDay,
    missed: series.missed,
    fixedTime: series.fixedTime !== null,
    slots: Object.fromEntries((series.fixedTime ?? []).map((s) => [s.weekday ?? 'all', { start: s.start, end: s.end }])),
    resourceIds: series.resources.map((r) => r.id),
    exceptions: series.exceptions,
  };
}
