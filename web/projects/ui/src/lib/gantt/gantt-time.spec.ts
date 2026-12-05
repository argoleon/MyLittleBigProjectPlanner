/**
 * Tests of the Gantt's time axis (L12-US01): planning dates as day
 * numbers whatever the time zone, ISO weeks, units, the width of a day at
 * each scale, the ticks and labels of the header, and the range a
 * timeline covers.
 */
import {
  GANTT_SCALES,
  addUnits,
  dayFrom,
  dayOf,
  dayWidth,
  ganttFormat,
  ganttTicks,
  isoOf,
  isoWeekOf,
  partsOf,
  startOf,
  tickLabel,
  timelineRange,
  weekdayOf,
} from './gantt-time';

describe('Gantt days', () => {
  it('counts calendar days, leap years and daylight saving changes included', () => {
    expect(dayOf('1970-01-01')).toBe(0);
    expect(dayOf('1969-12-31')).toBe(-1);
    expect(dayOf('2026-11-02')).toBe(dayFrom(2026, 11, 2));
    expect(dayOf('2024-03-01') - dayOf('2024-02-28')).toBe(2);
    // The night clocks change in Europe lasts one day like any other.
    expect(dayOf('2026-03-30') - dayOf('2026-03-29')).toBe(1);
    expect(dayOf('2026-10-26') - dayOf('2026-10-25')).toBe(1);
    for (const iso of ['2026-12-31', '2027-01-01', '1999-02-28', '2000-02-29'])
      expect(isoOf(dayOf(iso))).toBe(iso);
    expect(partsOf(dayOf('2026-11-02'))).toEqual({ year: 2026, month: 11, day: 2 });
  });

  it('knows the day of the week and the ISO week', () => {
    expect(weekdayOf(dayOf('2026-11-02'))).toBe(0); // a Monday
    expect(weekdayOf(dayOf('2026-11-08'))).toBe(6);
    expect(weekdayOf(dayOf('1969-12-29'))).toBe(0);
    expect(isoWeekOf(dayOf('2026-11-02'))).toEqual({ year: 2026, week: 45 });
    // 2026 has 53 weeks; 1 January 2027 still belongs to its last one.
    expect(isoWeekOf(dayOf('2026-12-31'))).toEqual({ year: 2026, week: 53 });
    expect(isoWeekOf(dayOf('2027-01-01'))).toEqual({ year: 2026, week: 53 });
    expect(isoWeekOf(dayOf('2027-01-04'))).toEqual({ year: 2027, week: 1 });
    expect(isoWeekOf(dayOf('2024-12-30'))).toEqual({ year: 2025, week: 1 });
  });

  it('finds the start of a unit and adds units', () => {
    const day = dayOf('2026-11-19');
    expect(isoOf(startOf(day, 'day'))).toBe('2026-11-19');
    expect(isoOf(startOf(day, 'week'))).toBe('2026-11-16');
    expect(isoOf(startOf(day, 'month'))).toBe('2026-11-01');
    expect(isoOf(startOf(day, 'quarter'))).toBe('2026-10-01');
    expect(isoOf(startOf(day, 'year'))).toBe('2026-01-01');
    expect(isoOf(addUnits(dayOf('2026-11-01'), 'month', 2))).toBe('2027-01-01');
    expect(isoOf(addUnits(dayOf('2026-10-01'), 'quarter', -1))).toBe('2026-07-01');
    expect(isoOf(addUnits(dayOf('2026-01-01'), 'year', 1))).toBe('2027-01-01');
    expect(isoOf(addUnits(day, 'week', -1))).toBe('2026-11-12');
  });
});

describe('Gantt scales', () => {
  it('gives each scale a day width, the week following its token', () => {
    expect(dayWidth('day', 48)).toBe(32);
    expect(dayWidth('week', 48) * 7).toBeCloseTo(48);
    expect(dayWidth('week', 56) * 7).toBeCloseTo(56);
    expect(dayWidth('month', 48) * 30).toBe(120);
    expect(dayWidth('quarter', 48) * 91).toBeCloseTo(136.5);
    // Coarser scales draw a day narrower.
    const widths = GANTT_SCALES.map((scale) => dayWidth(scale, 48));
    expect([...widths].sort((a, b) => b - a)).toEqual(widths);
  });

  it('cuts the header into whole units covering the days in view', () => {
    const weeks = ganttTicks('week', dayOf('2026-11-04'), dayOf('2026-11-20'));
    expect(weeks.map((tick) => isoOf(tick.start))).toEqual([
      '2026-11-02',
      '2026-11-09',
      '2026-11-16',
    ]);
    expect(weeks.every((tick) => tick.end - tick.start === 7)).toBe(true);
    const months = ganttTicks('month', dayOf('2026-11-30'), dayOf('2027-01-01'));
    expect(months.map((tick) => isoOf(tick.start))).toEqual([
      '2026-11-01',
      '2026-12-01',
      '2027-01-01',
    ]);
    expect(months.map((tick) => tick.end - tick.start)).toEqual([30, 31, 31]);
    expect(
      ganttTicks('quarter', dayOf('2026-02-10'), dayOf('2026-04-01')).map((tick) =>
        isoOf(tick.start),
      ),
    ).toEqual(['2026-01-01', '2026-04-01']);
    expect(ganttTicks('day', dayOf('2026-11-02'), dayOf('2026-11-03'))).toHaveLength(2);
  });

  it('labels the ticks in the reader’s language', () => {
    const en = ganttFormat('en-GB', { week: (n) => `W${n}`, quarter: (n) => `Q${n}` });
    const fr = ganttFormat('fr', { week: (n) => `S${n}`, quarter: (n) => `T${n}` });
    const week = ganttTicks('week', dayOf('2026-11-02'), dayOf('2026-11-02'))[0];
    const month = ganttTicks('month', dayOf('2026-11-02'), dayOf('2026-11-02'))[0];
    const quarter = ganttTicks('quarter', dayOf('2026-11-02'), dayOf('2026-11-02'))[0];
    const year = ganttTicks('year', dayOf('2026-11-02'), dayOf('2026-11-02'))[0];
    const day = ganttTicks('day', dayOf('2026-11-02'), dayOf('2026-11-02'))[0];
    expect(tickLabel(week, en, false)).toBe('W45');
    expect(tickLabel(week, fr, false)).toBe('S45');
    expect(tickLabel(month, en, true)).toBe('Nov 2026');
    expect(tickLabel(month, fr, true)).toBe('nov. 2026');
    expect(tickLabel(month, fr, false)).toBe('nov.');
    expect(tickLabel(quarter, fr, false)).toBe('T4');
    expect(tickLabel(year, en, true)).toBe('2026');
    expect(tickLabel(day, en, false)).toBe('2');
  });

  it('covers every dated row and today, with a margin, from a whole upper unit', () => {
    const rows = [
      { start: dayOf('2026-11-10'), end: dayOf('2026-12-04') },
      { start: null, end: dayOf('2027-01-20') },
      { start: null, end: null },
    ];
    const today = dayOf('2026-11-25');
    const week = timelineRange(rows, today, 'week');
    // A week before the first one, from the start of its month…
    expect(isoOf(week.start)).toBe('2026-11-01');
    // …and two weeks after the last one.
    expect(isoOf(week.end)).toBe('2027-02-08');
    const quarter = timelineRange(rows, today, 'quarter');
    expect(isoOf(quarter.start)).toBe('2026-01-01');
    expect(isoOf(quarter.end)).toBe('2027-10-01');
    // Without dates, around today.
    const empty = timelineRange([], today, 'day');
    expect(isoOf(empty.start)).toBe('2026-11-01');
    expect(isoOf(empty.end)).toBe('2026-11-28');
  });
});
