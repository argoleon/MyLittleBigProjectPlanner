/**
 * Tests of the Gantt's keyboard layer (L12-US05): what each key does, the
 * row reached, and the move previewed by the keys.
 */
import { GanttRow, dayOf } from 'ui';

import { GanttKey, ganttKeyAction, keyDrag, targetRow } from './gantt-keys';

const press = (key: string, more: Partial<GanttKey> = {}): GanttKey => ({
  key,
  shiftKey: false,
  altKey: false,
  ctrlKey: false,
  metaKey: false,
  ...more,
});

describe('ganttKeyAction', () => {
  it('moves between rows with the arrows, Home, End and the page keys', () => {
    expect(['ArrowUp', 'ArrowDown', 'Home', 'End', 'PageUp', 'PageDown'].map((key) => ganttKeyAction(press(key)))).toEqual([
      { kind: 'row', to: 'previous' },
      { kind: 'row', to: 'next' },
      { kind: 'row', to: 'first' },
      { kind: 'row', to: 'last' },
      { kind: 'row', to: 'pageUp' },
      { kind: 'row', to: 'pageDown' },
    ]);
  });

  it('moves a ticket with left and right, its end date with Shift', () => {
    expect(ganttKeyAction(press('ArrowLeft'))).toEqual({ kind: 'shift', mode: 'move', steps: -1 });
    expect(ganttKeyAction(press('ArrowRight'))).toEqual({ kind: 'shift', mode: 'move', steps: 1 });
    expect(ganttKeyAction(press('ArrowRight', { shiftKey: true }))).toEqual({ kind: 'shift', mode: 'end', steps: 1 });
    expect(ganttKeyAction(press('ArrowLeft', { shiftKey: true }))).toEqual({ kind: 'shift', mode: 'end', steps: -1 });
  });

  it('saves with Enter, cancels with Escape, opens the dependencies and the shortcuts', () => {
    expect(ganttKeyAction(press('Enter'))).toEqual({ kind: 'enter' });
    expect(ganttKeyAction(press('Escape'))).toEqual({ kind: 'cancel' });
    expect(ganttKeyAction(press('d'))).toEqual({ kind: 'dependencies' });
    expect(ganttKeyAction(press('D', { shiftKey: true }))).toEqual({ kind: 'dependencies' });
    expect(ganttKeyAction(press('ContextMenu'))).toEqual({ kind: 'dependencies' });
    expect(ganttKeyAction(press('F10', { shiftKey: true }))).toEqual({ kind: 'dependencies' });
    expect(ganttKeyAction(press('?', { shiftKey: true }))).toEqual({ kind: 'help' });
  });

  it('leaves Tab, other keys and the browser’s shortcuts alone', () => {
    expect(ganttKeyAction(press('Tab'))).toBeNull();
    expect(ganttKeyAction(press('x'))).toBeNull();
    expect(ganttKeyAction(press('F10'))).toBeNull();
    // Alt+← is the browser's Back.
    expect(ganttKeyAction(press('ArrowLeft', { altKey: true }))).toBeNull();
    expect(ganttKeyAction(press('ArrowDown', { ctrlKey: true }))).toBeNull();
    expect(ganttKeyAction(press('d', { metaKey: true }))).toBeNull();
  });
});

describe('targetRow', () => {
  it('stays within the rows', () => {
    expect(targetRow(0, 'previous', 10, 5)).toBe(0);
    expect(targetRow(3, 'previous', 10, 5)).toBe(2);
    expect(targetRow(9, 'next', 10, 5)).toBe(9);
    expect(targetRow(4, 'first', 10, 5)).toBe(0);
    expect(targetRow(4, 'last', 10, 5)).toBe(9);
    expect(targetRow(0, 'next', 0, 5)).toBe(0);
  });

  it('moves a page less one row, so that a row of the last page stays in view', () => {
    expect(targetRow(0, 'pageDown', 100, 11)).toBe(10);
    expect(targetRow(95, 'pageDown', 100, 11)).toBe(99);
    expect(targetRow(15, 'pageUp', 100, 11)).toBe(5);
    expect(targetRow(3, 'pageUp', 100, 11)).toBe(0);
    expect(targetRow(3, 'pageDown', 100, 1)).toBe(4);
  });
});

describe('keyDrag', () => {
  const monday = dayOf('2027-03-01');
  const task: GanttRow = { kind: 'task', start: monday, end: monday + 4, editable: true };

  it('moves by a day at the day and week scales, by a week at the month and quarter ones', () => {
    expect(keyDrag(task, 2, 'move', 1, 'day')).toEqual({
      row: 2,
      mode: 'move',
      from: { start: monday, end: monday + 4 },
      to: { start: monday + 1, end: monday + 5 },
      days: 1,
    });
    expect(keyDrag(task, 2, 'move', -2, 'week')?.to).toEqual({ start: monday - 2, end: monday + 2 });
    expect(keyDrag(task, 2, 'move', 1, 'month')?.days).toBe(7);
    expect(keyDrag(task, 2, 'move', -1, 'quarter')?.to).toEqual({ start: monday - 7, end: monday - 3 });
  });

  it('changes the end date, never before the start', () => {
    expect(keyDrag(task, 0, 'end', 2, 'day')).toMatchObject({ mode: 'end', to: { start: monday, end: monday + 6 }, days: 0 });
    expect(keyDrag(task, 0, 'end', -9, 'day')?.to).toEqual({ start: monday, end: monday });
  });

  it('only moves a milestone and a ticket with one date; nothing for no step', () => {
    const milestone: GanttRow = { kind: 'milestone', start: monday, end: monday, editable: true };
    expect(keyDrag(milestone, 0, 'end', 1, 'day')).toMatchObject({ mode: 'move', to: { start: monday + 1, end: monday + 1 } });
    expect(keyDrag({ ...task, start: null }, 0, 'end', 1, 'day')).toMatchObject({ mode: 'move', to: { start: null, end: monday + 5 } });
    expect(keyDrag(task, 0, 'move', 0, 'day')).toBeNull();
  });
});
