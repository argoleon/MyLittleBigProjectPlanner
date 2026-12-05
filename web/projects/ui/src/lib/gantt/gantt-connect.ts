/**
 * Drawing a dependency on the Gantt (specification §7, L12-US04): a handle
 * just past the end of an editable bar or milestone is dragged onto
 * another one, which becomes its successor (finish to start). Pure
 * functions in content coordinates; the engine follows the pointer and
 * draws the line, the screen asks for the lag and saves.
 */
import { GanttBox, GanttHit, GanttLink, GanttMetrics, GanttRow, shapeBox } from './gantt-geometry';

/** The gap between a shape's end and its handle, then the handle's reach, in pixels. */
export const GANTT_CONNECTOR_GAP = 2;
export const GANTT_CONNECTOR = 14;

/** Whether a dependency may be drawn from or to `row`: an editable, dated ticket or milestone. */
export function connectable(row: GanttRow | undefined): boolean {
  return (
    !!row &&
    !!row.editable &&
    row.kind !== 'group' &&
    (row.start !== null || row.end !== null)
  );
}

/**
 * The handle of the `index`-th row: a zone just past its shape's end, as
 * high as the shape and a little more; none for a row a dependency may
 * not start from.
 */
export function connectorBox(
  row: GanttRow | undefined,
  index: number,
  metrics: GanttMetrics,
): GanttBox | null {
  if (!row || !connectable(row)) return null;
  const shape = shapeBox(row, index, metrics);
  if (!shape) return null;
  const middle = shape.y + shape.height / 2;
  const half = Math.max(shape.height / 2 + 2, GANTT_CONNECTOR / 2);
  return {
    x: shape.x + shape.width + GANTT_CONNECTOR_GAP,
    y: middle - half,
    width: GANTT_CONNECTOR,
    height: 2 * half,
  };
}

/** The row whose handle is under (`x`, `y`), if any. */
export function connectorAt(
  x: number,
  y: number,
  rows: readonly GanttRow[],
  metrics: GanttMetrics,
): number | null {
  if (y < 0) return null;
  const index = Math.floor(y / metrics.rowHeight);
  const box = connectorBox(rows[index], index, metrics);
  if (!box) return null;
  const inside = x >= box.x && x <= box.x + box.width && y >= box.y && y <= box.y + box.height;
  return inside ? index : null;
}

/**
 * The successor a dependency from the row `from` dropped on `hit` would
 * have: another editable, dated shape, not already its successor.
 */
export function connectTarget(
  hit: GanttHit | null,
  from: number,
  rows: readonly GanttRow[],
  links: readonly GanttLink[],
): number | null {
  if (!hit || hit.part === 'row' || hit.row === from) return null;
  if (!connectable(rows[hit.row])) return null;
  if (links.some((link) => link.from === from && link.to === hit.row)) return null;
  return hit.row;
}
