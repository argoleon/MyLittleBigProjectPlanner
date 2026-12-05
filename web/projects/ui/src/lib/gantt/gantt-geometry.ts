/**
 * Where the Gantt draws things (specification §7, L12-US01): the rows and
 * days in view, the box of a row's bar or diamond, the route of a
 * finish-to-start dependency and what lies under the pointer. Pure
 * functions in content coordinates: x from the timeline's first day, y
 * from the first row's top, the header and the scroll left out.
 */
import { Day, GanttDates } from './gantt-time';

/** A row of the timeline: a project's summary, a ticket's bar, or a milestone's diamond. */
export interface GanttRow extends GanttDates {
  readonly kind: 'group' | 'task' | 'milestone';
  /** How much of a task is done, from 0 to 1. */
  readonly progress?: number;
  /** The reader may move or resize it (L12-US03). */
  readonly editable?: boolean;
}

/** A finish-to-start dependency, by the indexes of its rows: `to` starts after `from` ends. */
export interface GanttLink {
  readonly from: number;
  readonly to: number;
  /** Shown in the violation color (computed by the server, L12-US04). */
  readonly violated?: boolean;
}

/** The sizes the geometry needs, in CSS pixels. */
export interface GanttMetrics {
  readonly rowHeight: number;
  /** The width of a day at the current scale. */
  readonly dayWidth: number;
  /** The timeline's first day, at x = 0. */
  readonly origin: Day;
}

/** The rows or days at least partly in view: first and last, included; `last < first` when none. */
export interface GanttSpan {
  readonly first: number;
  readonly last: number;
}

/** The rows at least partly in a viewport of `height` scrolled by `scrollTop`. */
export function visibleRows(
  scrollTop: number,
  height: number,
  rowHeight: number,
  count: number,
): GanttSpan {
  if (count === 0 || height <= 0) return { first: 0, last: -1 };
  const first = Math.min(count - 1, Math.max(0, Math.floor(scrollTop / rowHeight)));
  const last = Math.min(count - 1, Math.floor((scrollTop + height - 1) / rowHeight));
  return { first, last };
}

/** The days at least partly in a viewport of `width` scrolled by `scrollLeft`. */
export function visibleDays(scrollLeft: number, width: number, metrics: GanttMetrics): GanttSpan {
  const first = dayAt(scrollLeft, metrics);
  return { first, last: dayAt(scrollLeft + Math.max(width, 1) - 1e-6, metrics) };
}

/** The x of the start of `day`. */
export function xOf(day: Day, metrics: GanttMetrics): number {
  return (day - metrics.origin) * metrics.dayWidth;
}

/** The day under `x`. */
export function dayAt(x: number, metrics: GanttMetrics): Day {
  return metrics.origin + Math.floor(x / metrics.dayWidth);
}

/** A rectangle, in content coordinates. */
export interface GanttBox {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

/** Heights of the shapes, as parts of the row height. */
const BAR = 0.56;
const SUMMARY = 6;
const DIAMOND = 0.42;
/** The narrowest bar drawn, so that a one-day ticket shows at the quarter scale. */
const MIN_WIDTH = 3;

/**
 * The box of the shape of `row`, the `index`-th row: a bar from its start
 * to the end of its due date, the diamond of a milestone on its day, or
 * none without a date. A row with one date only lasts that day.
 */
export function shapeBox(row: GanttRow, index: number, metrics: GanttMetrics): GanttBox | null {
  const start = row.start ?? row.end;
  const end = row.end ?? row.start;
  if (start === null || end === null) return null;
  const { rowHeight, dayWidth } = metrics;
  const top = index * rowHeight;
  if (row.kind === 'milestone') {
    const size = Math.round(rowHeight * DIAMOND);
    const center = xOf(start, metrics) + dayWidth / 2;
    return { x: center - size / 2, y: top + (rowHeight - size) / 2, width: size, height: size };
  }
  const height = row.kind === 'group' ? SUMMARY : Math.round(rowHeight * BAR);
  const x = xOf(Math.min(start, end), metrics);
  const width = Math.max(MIN_WIDTH, (Math.abs(end - start) + 1) * dayWidth);
  return { x, y: top + (rowHeight - height) / 2, width, height };
}

/** How far a dependency line runs out of a bar before it turns. */
export const GANTT_LINK_GAP = 8;

/**
 * The route of a finish-to-start dependency from the end of `from` to the
 * start of `to` (their boxes): out to the right, then down or up to the
 * successor's row and into its start; when the successor starts before
 * the line could reach it, around between the two rows and back. The last
 * point is the arrow's tip, pointing right.
 */
export function linkRoute(from: GanttBox, to: GanttBox): number[] {
  const x0 = from.x + from.width;
  const y0 = from.y + from.height / 2;
  const x1 = to.x;
  const y1 = to.y + to.height / 2;
  const out = x0 + GANTT_LINK_GAP;
  if (x1 - GANTT_LINK_GAP >= out) return [x0, y0, out, y0, out, y1, x1, y1];
  // Back around, between the two rows: below the predecessor going down,
  // above it going up.
  const between =
    y1 >= y0
      ? from.y + from.height + (to.y - (from.y + from.height)) / 2
      : to.y + to.height + (from.y - (to.y + to.height)) / 2;
  const back = x1 - GANTT_LINK_GAP;
  return [x0, y0, out, y0, out, between, back, between, back, y1, x1, y1];
}

/** Whether a dependency between the rows `from` and `to` may cross the rows in `rows`. */
export function linkInRows(link: GanttLink, rows: GanttSpan): boolean {
  return Math.min(link.from, link.to) <= rows.last && Math.max(link.from, link.to) >= rows.first;
}

/** What lies under the pointer: a row's shape, its start or end edge, or only its row. */
export interface GanttHit {
  readonly row: number;
  readonly part: 'start' | 'end' | 'body' | 'row';
}

/** How close to an edge of a bar the pointer resizes it, in pixels. */
export const GANTT_EDGE = 6;

/**
 * What is under the point (`x`, `y`): the row by its height, then the
 * shape by its box, its edges within `GANTT_EDGE` pixels for tasks wide enough
 * to keep a body. No color picking: the geometry alone answers, in
 * constant time.
 */
export function hitTest(
  x: number,
  y: number,
  rows: readonly GanttRow[],
  metrics: GanttMetrics,
): GanttHit | null {
  if (y < 0 || x < 0) return null;
  const index = Math.floor(y / metrics.rowHeight);
  const row = rows[index];
  if (!row) return null;
  const box = shapeBox(row, index, metrics);
  // A little slack around thin shapes, so that they stay easy to reach.
  const slack = 2;
  if (
    !box ||
    x < box.x - slack ||
    x > box.x + box.width + slack ||
    y < box.y - slack ||
    y > box.y + box.height + slack
  ) {
    return { row: index, part: 'row' };
  }
  if (row.kind === 'task' && box.width >= 3 * GANTT_EDGE) {
    if (x <= box.x + GANTT_EDGE) return { row: index, part: 'start' };
    if (x >= box.x + box.width - GANTT_EDGE) return { row: index, part: 'end' };
  }
  return { row: index, part: 'body' };
}
