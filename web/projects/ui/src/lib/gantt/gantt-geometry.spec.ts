/**
 * Tests of the Gantt's geometry (L12-US01): the rows and days in view,
 * dates to pixels at each scale, the boxes of bars, summaries and
 * milestones, the route of a finish-to-start dependency and hit testing.
 */
import {
  GANTT_EDGE,
  GANTT_LINK_GAP,
  GanttMetrics,
  GanttRow,
  dayAt,
  hitTest,
  linkInRows,
  linkRoute,
  shapeBox,
  visibleDays,
  visibleRows,
  xOf,
} from './gantt-geometry';
import { GANTT_SCALES, dayOf, dayWidth } from './gantt-time';

const origin = dayOf('2026-11-02');
const week: GanttMetrics = { rowHeight: 36, dayWidth: dayWidth('week', 48), origin };

describe('Gantt viewport', () => {
  it('draws only the rows in view', () => {
    expect(visibleRows(0, 360, 36, 5000)).toEqual({ first: 0, last: 9 });
    expect(visibleRows(37, 360, 36, 5000)).toEqual({ first: 1, last: 11 });
    expect(visibleRows(36 * 4995, 360, 36, 5000)).toEqual({ first: 4995, last: 4999 });
    expect(visibleRows(0, 360, 36, 0)).toEqual({ first: 0, last: -1 });
    expect(visibleRows(0, 0, 36, 10)).toEqual({ first: 0, last: -1 });
  });

  it('maps dates to pixels and back at every scale', () => {
    for (const scale of GANTT_SCALES) {
      const metrics: GanttMetrics = { rowHeight: 36, dayWidth: dayWidth(scale, 48), origin };
      expect(xOf(origin, metrics)).toBe(0);
      const day = dayOf('2027-03-15');
      expect(xOf(day, metrics)).toBeCloseTo((day - origin) * metrics.dayWidth);
      expect(dayAt(xOf(day, metrics), metrics)).toBe(day);
      expect(dayAt(xOf(day, metrics) + metrics.dayWidth - 0.01, metrics)).toBe(day);
      expect(dayAt(xOf(day + 1, metrics), metrics)).toBe(day + 1);
    }
    // A week is the token's width at the week scale.
    expect(xOf(origin + 7, week)).toBeCloseTo(48);
  });

  it('draws only the days in view', () => {
    const days = visibleDays(100, 480, week);
    expect(days.first).toBe(origin + 14);
    expect(days.last).toBe(origin + 84);
  });
});

describe('Gantt shapes', () => {
  const task: GanttRow = { kind: 'task', start: origin + 7, end: origin + 13, progress: 0.5 };

  it('draws a bar from its start to the end of its due date, centered in its row', () => {
    const box = shapeBox(task, 2, week);
    expect(box).not.toBeNull();
    expect(box?.x).toBeCloseTo(48);
    expect(box?.width).toBeCloseTo(48);
    expect(box?.height).toBe(20);
    expect(box?.y).toBe(2 * 36 + 8);
  });

  it('draws a thin summary, a diamond on a milestone’s day, nothing without dates', () => {
    const summary = shapeBox({ kind: 'group', start: origin, end: origin + 27 }, 0, week);
    expect(summary?.height).toBe(6);
    expect(summary?.width).toBeCloseTo(4 * 48);
    const milestone = shapeBox({ kind: 'milestone', start: origin + 7, end: origin + 7 }, 1, week);
    expect(milestone?.width).toBe(milestone?.height);
    expect((milestone?.x ?? 0) + (milestone?.width ?? 0) / 2).toBeCloseTo(48 + week.dayWidth / 2);
    expect(shapeBox({ kind: 'task', start: null, end: null }, 0, week)).toBeNull();
  });

  it('gives a ticket with one date that day, and a one-day ticket a visible width', () => {
    expect(shapeBox({ kind: 'task', start: null, end: origin + 7 }, 0, week)?.x).toBeCloseTo(48);
    const quarter: GanttMetrics = { ...week, dayWidth: dayWidth('quarter', 48) };
    expect(shapeBox({ kind: 'task', start: origin, end: origin }, 0, quarter)?.width).toBe(3);
  });
});

describe('Gantt dependencies', () => {
  const from = { x: 100, y: 8, width: 50, height: 20 };

  it('runs out of the predecessor’s end, down and into the successor’s start', () => {
    const to = { x: 200, y: 44, width: 40, height: 20 };
    expect(linkRoute(from, to)).toEqual([
      150,
      18,
      150 + GANTT_LINK_GAP,
      18,
      150 + GANTT_LINK_GAP,
      54,
      200,
      54,
    ]);
  });

  it('goes around between the rows when the successor starts too early', () => {
    const to = { x: 120, y: 44, width: 40, height: 20 };
    const route = linkRoute(from, to);
    // Out, down between the rows, back left before the successor, into it.
    expect(route).toEqual([150, 18, 158, 18, 158, 36, 112, 36, 112, 54, 120, 54]);
    // Upwards, between the rows too.
    const above = { x: 120, y: -28, width: 40, height: 20 };
    expect(linkRoute(from, above)).toEqual([150, 18, 158, 18, 158, 0, 112, 0, 112, -18, 120, -18]);
  });

  it('keeps the dependencies that may cross the rows in view', () => {
    const rows = { first: 100, last: 120 };
    expect(linkInRows({ from: 105, to: 106 }, rows)).toBe(true);
    expect(linkInRows({ from: 10, to: 4000 }, rows)).toBe(true);
    expect(linkInRows({ from: 4000, to: 110 }, rows)).toBe(true);
    expect(linkInRows({ from: 10, to: 99 }, rows)).toBe(false);
    expect(linkInRows({ from: 121, to: 500 }, rows)).toBe(false);
  });
});

describe('Gantt hit testing', () => {
  const rows: GanttRow[] = [
    { kind: 'group', start: origin, end: origin + 27 },
    { kind: 'task', start: origin + 7, end: origin + 13 },
    { kind: 'milestone', start: origin + 14, end: origin + 14 },
    { kind: 'task', start: null, end: null },
  ];

  it('finds a bar’s body and edges, a milestone, or only the row', () => {
    const y = 36 + 18;
    expect(hitTest(48 + 24, y, rows, week)).toEqual({ row: 1, part: 'body' });
    expect(hitTest(48 + 1, y, rows, week)).toEqual({ row: 1, part: 'start' });
    expect(hitTest(96 - 1, y, rows, week)).toEqual({ row: 1, part: 'end' });
    expect(hitTest(48 + GANTT_EDGE + 2, y, rows, week)).toEqual({ row: 1, part: 'body' });
    expect(hitTest(300, y, rows, week)).toEqual({ row: 1, part: 'row' });
    expect(hitTest(96 + week.dayWidth / 2, 2 * 36 + 18, rows, week)).toEqual({
      row: 2,
      part: 'body',
    });
    expect(hitTest(10, 3 * 36 + 18, rows, week)).toEqual({ row: 3, part: 'row' });
    // Summaries have no edges.
    expect(hitTest(1, 18, rows, week)).toEqual({ row: 0, part: 'body' });
    expect(hitTest(10, 5 * 36, rows, week)).toBeNull();
    expect(hitTest(-1, 18, rows, week)).toBeNull();
  });
});
