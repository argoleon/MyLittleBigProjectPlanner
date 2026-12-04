/**
 * Tests of drawing a dependency (L12-US04): where the handle of a shape
 * is, which rows a dependency may start from and end on.
 */
import {
  GANTT_CONNECTOR,
  GANTT_CONNECTOR_GAP,
  connectTarget,
  connectable,
  connectorAt,
  connectorBox,
} from './gantt-connect';
import { GanttMetrics, GanttRow, shapeBox } from './gantt-geometry';
import { dayOf } from './gantt-time';

const monday = dayOf('2027-03-01');
const friday = dayOf('2027-03-05');
const metrics: GanttMetrics = { rowHeight: 36, dayWidth: 32, origin: monday - 7 };
const task: GanttRow = { kind: 'task', start: monday, end: friday, editable: true };
const milestone: GanttRow = { kind: 'milestone', start: friday, end: friday, editable: true };

describe('connectable', () => {
  it('takes editable, dated tickets and milestones only', () => {
    expect(connectable(task)).toBe(true);
    expect(connectable(milestone)).toBe(true);
    expect(connectable({ ...task, start: null })).toBe(true);
    expect(connectable({ ...task, start: null, end: null })).toBe(false);
    expect(connectable({ ...task, editable: false })).toBe(false);
    expect(connectable({ ...task, kind: 'group' })).toBe(false);
    expect(connectable(undefined)).toBe(false);
  });
});

describe('connectorBox and connectorAt', () => {
  it('puts the handle just past the end of the shape, as high as it and more', () => {
    const shape = shapeBox(task, 1, metrics)!;
    const handle = connectorBox(task, 1, metrics)!;
    expect(handle.x).toBe(shape.x + shape.width + GANTT_CONNECTOR_GAP);
    expect(handle.width).toBe(GANTT_CONNECTOR);
    expect(handle.y).toBeLessThan(shape.y);
    expect(handle.y + handle.height).toBeGreaterThan(shape.y + shape.height);
    const middle = handle.y + handle.height / 2;
    expect(connectorAt(handle.x + 4, middle, [milestone, task], metrics)).toBe(1);
    // On the shape itself, its resize edge: no handle; nor past it, nor above.
    expect(connectorAt(shape.x + shape.width - 2, middle, [milestone, task], metrics)).toBeNull();
    expect(connectorAt(handle.x + GANTT_CONNECTOR + 2, middle, [milestone, task], metrics)).toBeNull();
    expect(connectorAt(handle.x + 4, 1 * 36 + 1, [milestone, task], metrics)).toBeNull();
    expect(connectorAt(handle.x + 4, -1, [milestone, task], metrics)).toBeNull();
  });

  it('has none on a row a dependency may not start from', () => {
    expect(connectorBox({ ...task, editable: false }, 0, metrics)).toBeNull();
    expect(connectorBox({ kind: 'group', start: monday, end: friday, editable: true }, 0, metrics)).toBeNull();
    const handle = connectorBox(milestone, 0, metrics)!;
    expect(connectorAt(handle.x + 2, 18, [{ ...milestone, editable: false }], metrics)).toBeNull();
  });
});

describe('connectTarget', () => {
  const rows: GanttRow[] = [task, milestone, { ...task, editable: false }, { ...task, start: null, end: null }];

  it('ends on the shape of another editable, dated row', () => {
    expect(connectTarget({ row: 1, part: 'body' }, 0, rows, [])).toBe(1);
    expect(connectTarget({ row: 0, part: 'start' }, 1, rows, [])).toBe(0);
  });

  it('ends nowhere beside a shape, on itself, a read-only row or an existing successor', () => {
    expect(connectTarget(null, 0, rows, [])).toBeNull();
    expect(connectTarget({ row: 1, part: 'row' }, 0, rows, [])).toBeNull();
    expect(connectTarget({ row: 0, part: 'body' }, 0, rows, [])).toBeNull();
    expect(connectTarget({ row: 2, part: 'body' }, 0, rows, [])).toBeNull();
    expect(connectTarget({ row: 3, part: 'body' }, 0, rows, [])).toBeNull();
    expect(connectTarget({ row: 1, part: 'body' }, 0, rows, [{ from: 0, to: 1 }])).toBeNull();
    // The other way round is for the server to refuse: a cycle.
    expect(connectTarget({ row: 0, part: 'body' }, 1, rows, [{ from: 0, to: 1 }])).toBe(0);
  });
});
