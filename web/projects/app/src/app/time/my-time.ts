import { TimeDayTotal, TimeEntry, addDays, mondayOf, parseLocalDate } from 'ui';

/** A day of "My time": its date and the time logged on it, billable time apart. */
export interface DayRow {
  readonly kind: 'day';
  readonly date: string;
  readonly minutes: number;
  readonly billableMinutes: number;
}

/** An entry of "My time", under its day. */
export interface EntryRow {
  readonly kind: 'entry';
  readonly entry: TimeEntry;
}

export type MyTimeRow = DayRow | EntryRow;

/** A week of "My time": Monday to Sunday, local dates. */
export interface Week {
  readonly from: string;
  readonly to: string;
}

/**
 * The week to show: the one of `requested` (any of its days, a local date)
 * when it is one and not after the week of `today`, else the week of `today`.
 */
export function weekOf(today: string, requested?: string | null): Week {
  const current = mondayOf(today);
  const asked = requested && parseLocalDate(requested) ? mondayOf(requested) : current;
  const from = asked > current ? current : asked;
  return { from, to: addDays(from, 6) };
}

/** The week `weeks` later (earlier when negative) than `week`. */
export function shiftWeek(week: Week, weeks: number): Week {
  const from = addDays(week.from, weeks * 7);
  return { from, to: addDays(from, 6) };
}

/**
 * The rows of the table: each day with time logged, then its entries, in
 * the order of `entries` (oldest day first). A day's totals come from
 * `days` (the whole period, whatever was read), else add up its entries.
 */
export function rowsOf(entries: readonly TimeEntry[], days: readonly TimeDayTotal[]): MyTimeRow[] {
  const rows: MyTimeRow[] = [];
  let current: string | null = null;
  for (const entry of entries) {
    if (entry.workDate !== current) {
      current = entry.workDate;
      const date = current;
      const total = days.find((day) => day.date === date);
      const ofDay = entries.filter((e) => e.workDate === date);
      rows.push({
        kind: 'day',
        date,
        minutes: total?.minutes ?? ofDay.reduce((sum, e) => sum + e.minutes, 0),
        billableMinutes: total?.billableMinutes ?? ofDay.reduce((sum, e) => sum + (e.billable ? e.minutes : 0), 0),
      });
    }
    rows.push({ kind: 'entry', entry });
  }
  return rows;
}
