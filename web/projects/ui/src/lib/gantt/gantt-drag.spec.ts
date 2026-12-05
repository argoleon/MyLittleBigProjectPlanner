/**
 * Tests of moving and resizing bars (L12-US03): what a press grabs, the
 * snapping to the scale, and the dates a drag gives.
 */
import { dragMode, dragOf, draggedDates, snapDays, snappedDays } from './gantt-drag';
import { GanttRow } from './gantt-geometry';
import { dayOf } from './gantt-time';

const monday = dayOf('2027-03-01');
const friday = dayOf('2027-03-05');
const task: GanttRow = { kind: 'task', start: monday, end: friday, editable: true };

describe('dragMode', () => {
  it('moves a body, resizes by the edges', () => {
    expect(dragMode({ row: 0, part: 'body' }, task)).toBe('move');
    expect(dragMode({ row: 0, part: 'start' }, task)).toBe('start');
    expect(dragMode({ row: 0, part: 'end' }, task)).toBe('end');
  });

  it('grabs nothing beside a shape, on a summary, an undated or a read-only row', () => {
    expect(dragMode(null, task)).toBeNull();
    expect(dragMode({ row: 0, part: 'row' }, task)).toBeNull();
    expect(dragMode({ row: 0, part: 'body' }, { ...task, kind: 'group' })).toBeNull();
    expect(dragMode({ row: 0, part: 'body' }, { ...task, start: null, end: null })).toBeNull();
    expect(dragMode({ row: 0, part: 'body' }, { ...task, editable: false })).toBeNull();
    expect(dragMode({ row: 0, part: 'body' }, { kind: 'task', start: monday, end: friday })).toBeNull();
  });

  it('only moves a milestone and a ticket with one date', () => {
    const milestone: GanttRow = { kind: 'milestone', start: friday, end: friday, editable: true };
    expect(dragMode({ row: 0, part: 'end' }, milestone)).toBe('move');
    expect(dragMode({ row: 0, part: 'start' }, { ...task, start: null })).toBe('move');
  });
});

describe('snapping', () => {
  it('snaps to a day at the day and week scales, a week at the month and quarter ones', () => {
    expect([snapDays('day'), snapDays('week'), snapDays('month'), snapDays('quarter')]).toEqual([
      1, 1, 7, 7,
    ]);
  });

  it('rounds the pointer move to the nearest snap', () => {
    expect(snappedDays(50, 32, 1)).toBe(2);
    expect(snappedDays(-50, 32, 1)).toBe(-2);
    expect(snappedDays(10, 32, 1)).toBe(0);
    // A month scale day of 4 px: 30 px is about a week.
    expect(snappedDays(30, 4, 7)).toBe(7);
    expect(snappedDays(10, 4, 7)).toBe(0);
    expect(snappedDays(-1, 4, 7)).toBe(0);
    expect(Object.is(snappedDays(-1, 4, 7), -0)).toBe(false);
    expect(snappedDays(100, 0, 1)).toBe(0);
  });
});

describe('draggedDates', () => {
  it('moves both dates, or one without passing the other', () => {
    expect(draggedDates(task, 'move', 7)).toEqual({ start: monday + 7, end: friday + 7 });
    expect(draggedDates(task, 'start', 2)).toEqual({ start: monday + 2, end: friday });
    expect(draggedDates(task, 'start', 9)).toEqual({ start: friday, end: friday });
    expect(draggedDates(task, 'end', -9)).toEqual({ start: monday, end: monday });
    expect(draggedDates(task, 'end', 3)).toEqual({ start: monday, end: friday + 3 });
  });

  it('moves the only date of a ticket that has one', () => {
    expect(draggedDates({ ...task, start: null }, 'move', -3)).toEqual({ start: null, end: friday - 3 });
  });
});

describe('dragOf', () => {
  it('tells the row, its dates before and after, and the offset of a move only', () => {
    expect(dragOf(task, 4, 'move', 7)).toEqual({
      row: 4,
      mode: 'move',
      from: { start: monday, end: friday },
      to: { start: monday + 7, end: friday + 7 },
      days: 7,
    });
    expect(dragOf(task, 4, 'end', 2)?.days).toBe(0);
  });

  it('is nothing when the dates stay', () => {
    expect(dragOf(task, 0, 'move', 0)).toBeNull();
    expect(dragOf({ ...task, end: monday }, 0, 'end', -3)).toBeNull();
  });
});
