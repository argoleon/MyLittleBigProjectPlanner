/**
 * The Gantt's keyboard layer (specification §7 and §19, L12-US05): what a
 * key does in the grid of the table part, where focus lives, and the move
 * a ticket previews when moved with the keys. Pure functions; the screen
 * focuses the rows, shows the ghost and saves.
 */
import { GanttDrag, GanttRow, GanttScale, dragOf, snapDays } from 'ui';

/** What a key does in the grid. */
export type GanttKeyAction =
  /** Focus another row. */
  | { readonly kind: 'row'; readonly to: 'previous' | 'next' | 'first' | 'last' | 'pageUp' | 'pageDown' }
  /** Move the focused ticket, or its end date, one step earlier (−1) or later (+1): a preview. */
  | { readonly kind: 'shift'; readonly mode: 'move' | 'end'; readonly steps: -1 | 1 }
  /** Save the move previewed, or open the ticket. */
  | { readonly kind: 'enter' }
  /** Put the ticket back. */
  | { readonly kind: 'cancel' }
  /** Open the focused ticket's dependencies. */
  | { readonly kind: 'dependencies' }
  /** Show the shortcuts. */
  | { readonly kind: 'help' };

/** The parts of a keyboard event the grid reads. */
export interface GanttKey {
  readonly key: string;
  readonly shiftKey: boolean;
  readonly altKey: boolean;
  readonly ctrlKey: boolean;
  readonly metaKey: boolean;
}

/**
 * What `event` does, or null when the grid leaves it to the browser (Tab,
 * shortcuts with Alt, Control or Meta: Alt+← is the browser's Back).
 */
export function ganttKeyAction(event: GanttKey): GanttKeyAction | null {
  const { key, shiftKey } = event;
  if (key === 'ContextMenu' || (key === 'F10' && shiftKey)) return { kind: 'dependencies' };
  if (event.altKey || event.ctrlKey || event.metaKey) return null;
  switch (key) {
    case 'ArrowUp':
      return { kind: 'row', to: 'previous' };
    case 'ArrowDown':
      return { kind: 'row', to: 'next' };
    case 'Home':
      return { kind: 'row', to: 'first' };
    case 'End':
      return { kind: 'row', to: 'last' };
    case 'PageUp':
      return { kind: 'row', to: 'pageUp' };
    case 'PageDown':
      return { kind: 'row', to: 'pageDown' };
    case 'ArrowLeft':
      return { kind: 'shift', mode: shiftKey ? 'end' : 'move', steps: -1 };
    case 'ArrowRight':
      return { kind: 'shift', mode: shiftKey ? 'end' : 'move', steps: 1 };
    case 'Enter':
      return { kind: 'enter' };
    case 'Escape':
      return { kind: 'cancel' };
    case 'd':
    case 'D':
      return { kind: 'dependencies' };
    case '?':
      return { kind: 'help' };
    default:
      return null;
  }
}

/** The row focused after moving `to` from `current`, among `count` rows, `page` of them in view. */
export function targetRow(
  current: number,
  to: 'previous' | 'next' | 'first' | 'last' | 'pageUp' | 'pageDown',
  count: number,
  page: number,
): number {
  if (count === 0) return 0;
  const step = Math.max(1, page - 1);
  const target = {
    previous: current - 1,
    next: current + 1,
    first: 0,
    last: count - 1,
    pageUp: current - step,
    pageDown: current + step,
  }[to];
  return Math.min(count - 1, Math.max(0, target));
}

/**
 * The move of `row` (the `index`-th) by `steps` steps of the scale (as a
 * drag snaps: a day at the day and week scales, a week at the month and
 * quarter ones), or of its end date; a milestone or a ticket with one date
 * only moves. Null when nothing changes.
 */
export function keyDrag(
  row: GanttRow,
  index: number,
  mode: 'move' | 'end',
  steps: number,
  scale: GanttScale,
): GanttDrag | null {
  const oneDay = row.kind === 'milestone' || row.start === null || row.end === null;
  return dragOf(row, index, mode === 'end' && !oneDay ? 'end' : 'move', steps * snapDays(scale));
}
