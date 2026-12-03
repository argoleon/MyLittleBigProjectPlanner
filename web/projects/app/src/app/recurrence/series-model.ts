import {
  NonWorkingDayPolicy,
  RecurringSeries,
  RecurringSeriesBody,
  SeriesFrequency,
  SeriesMissedPolicy,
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
  readonly resourceIds: readonly string[];
  readonly exceptions: readonly string[];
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
  return body;
}

/** The whole series to create; `null` while the start is missing. */
export function bodyOf(value: SeriesFormValue): RecurringSeriesBody | null {
  const recurrence = recurrenceOf(value);
  if (!recurrence) return null;
  return { ...recurrence, summary: value.summary.trim(), typeId: value.typeId || null, duration: value.duration.trim(), missed: value.missed };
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
    resourceIds: series.resources.map((r) => r.id),
    exceptions: series.exceptions,
  };
}
