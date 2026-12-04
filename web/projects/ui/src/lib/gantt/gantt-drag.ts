/**
 * Moving and resizing bars on the Gantt (specification §7, L12-US03): what
 * a pointer may grab, how far it moved in days once snapped to the scale,
 * and the dates that gives. Pure functions; the engine follows the
 * pointer and draws the ghost, the screen saves.
 */
import { GanttHit, GanttRow } from './gantt-geometry';
import { Day, GanttScale } from './gantt-time';

/** What a drag does: moves the whole bar, or one of its dates. */
export type GanttDragMode = 'move' | 'start' | 'end';

/** A drag in progress, or ended: the row and its dates before and now. */
export interface GanttDrag {
  readonly row: number;
  readonly mode: GanttDragMode;
  readonly from: { readonly start: Day | null; readonly end: Day | null };
  readonly to: { readonly start: Day | null; readonly end: Day | null };
  /** The offset of a move, in days (0 for a resize). */
  readonly days: number;
}

/** How far the pointer moves before a press becomes a drag, in pixels. */
export const GANTT_DRAG_THRESHOLD = 3;

/**
 * What a press on `hit` drags: nothing on a summary, an undated row, a row
 * not `editable` or beside the shape; a milestone and a ticket with one
 * date only move; a ticket's edges resize it.
 */
export function dragMode(hit: GanttHit | null, row: GanttRow | undefined): GanttDragMode | null {
  if (!hit || !row || !row.editable || row.kind === 'group' || hit.part === 'row') return null;
  if (row.start === null && row.end === null) return null;
  if (row.kind === 'milestone' || row.start === null || row.end === null) return 'move';
  if (hit.part === 'start') return 'start';
  if (hit.part === 'end') return 'end';
  return 'move';
}

/**
 * The days a drag snaps to at `scale`: a day at the day and week scales, a
 * week at the month and quarter ones (a bar moved there keeps its
 * weekdays).
 */
export function snapDays(scale: GanttScale): number {
  return scale === 'day' || scale === 'week' ? 1 : 7;
}

/** The pointer's move of `dx` pixels, in days snapped to `snap`. */
export function snappedDays(dx: number, dayWidth: number, snap: number): number {
  if (dayWidth <= 0) return 0;
  const days = Math.round(dx / dayWidth / snap) * snap;
  return days === 0 ? 0 : days;
}

/**
 * The dates of `row` dragged by `days` in `mode`: a move shifts both, a
 * resize one, never past the other (a ticket keeps at least a day).
 */
export function draggedDates(
  row: GanttRow,
  mode: GanttDragMode,
  days: number,
): { start: Day | null; end: Day | null } {
  const shift = (day: Day | null) => (day === null ? null : day + days);
  if (mode === 'move') return { start: shift(row.start), end: shift(row.end) };
  if (row.start === null || row.end === null) return { start: row.start, end: row.end };
  if (mode === 'start') return { start: Math.min(row.start + days, row.end), end: row.end };
  return { start: row.start, end: Math.max(row.end + days, row.start) };
}

/** The drag of `row` (the `index`-th) by `days`, or null when nothing changed. */
export function dragOf(
  row: GanttRow,
  index: number,
  mode: GanttDragMode,
  days: number,
): GanttDrag | null {
  const to = draggedDates(row, mode, days);
  if (to.start === row.start && to.end === row.end) return null;
  return {
    row: index,
    mode,
    from: { start: row.start, end: row.end },
    to,
    days: mode === 'move' ? days : 0,
  };
}
