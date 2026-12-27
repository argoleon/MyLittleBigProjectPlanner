/**
 * Tests of the Gantt timeline (L12-US01): the component (integration)
 * sizes the scrolled area from the rows and the scale and stacks the
 * engine's four canvases; the engine, on a recording canvas, draws only
 * the rows and dependencies in view of 5,000 rows, redraws only the
 * layers a change touches, and reads its colors from the theme's tokens.
 * The synthetic data of the benchmark is deterministic.
 */
import { Component, signal, viewChild } from '@angular/core';
import { TestBed } from '@angular/core/testing';

import { axeViolations } from '../testing/axe';
import { syntheticGantt } from '../testing/gantt-synthetic';
import {
  GANTT_COLORS,
  GANTT_FONTS,
  GANTT_HEADER_HEIGHT,
  GanttEngine,
  GanttFrame,
} from './gantt-engine';
import { GanttDrag } from './gantt-drag';
import { GanttLink, GanttRow, xOf } from './gantt-geometry';
import { GanttScale, dayOf, ganttFormat, timelineRange } from './gantt-time';
import { GanttTimeline } from './gantt';

const format = ganttFormat('en', { week: (n) => `W${n}`, quarter: (n) => `Q${n}` });

@Component({
  imports: [GanttTimeline],
  template: `<ui-gantt-timeline
    [rows]="rows()"
    [links]="links()"
    [scale]="scale()"
    [today]="today"
    [format]="format"
    label="Timeline"
    (scrolled)="top.set($event)"
  />`,
})
class Host {
  readonly timeline = viewChild.required(GanttTimeline);
  readonly top = signal<number | null>(null);
  readonly rows = signal<readonly GanttRow[]>([
    { kind: 'group', start: dayOf('2026-11-02'), end: dayOf('2026-12-18') },
    { kind: 'task', start: dayOf('2026-11-02'), end: dayOf('2026-11-06'), progress: 1 },
    { kind: 'milestone', start: dayOf('2026-12-09'), end: dayOf('2026-12-09') },
    { kind: 'task', start: null, end: null },
  ]);
  readonly links = signal<readonly GanttLink[]>([{ from: 1, to: 2 }]);
  readonly scale = signal<GanttScale>('week');
  readonly today = dayOf('2026-11-08');
  readonly format = format;
}

describe('GanttTimeline', () => {
  async function render() {
    const fixture = TestBed.createComponent(Host);
    fixture.detectChanges();
    await fixture.whenStable();
    const element: HTMLElement = fixture.nativeElement;
    return { fixture, element, spacer: element.querySelector<HTMLElement>('.spacer')! };
  }

  it('sizes the scrolled area as the whole timeline at the scale', async () => {
    const { fixture, spacer } = await render();
    const rows = fixture.componentInstance.rows();
    const range = timelineRange(rows, fixture.componentInstance.today, 'week');
    expect(spacer.style.height).toBe(`${GANTT_HEADER_HEIGHT + 4 * 36}px`);
    expect(parseFloat(spacer.style.width)).toBeCloseTo(((range.end - range.start) * 48) / 7);

    fixture.componentInstance.scale.set('day');
    fixture.detectChanges();
    await fixture.whenStable();
    const days = timelineRange(rows, fixture.componentInstance.today, 'day');
    expect(parseFloat(spacer.style.width)).toBe((days.end - days.start) * 32);

    fixture.componentInstance.rows.set(rows.slice(0, 2));
    fixture.detectChanges();
    await fixture.whenStable();
    expect(spacer.style.height).toBe(`${GANTT_HEADER_HEIGHT + 2 * 36}px`);
  });

  it('stacks four canvases, hidden from assistive technologies, over a named scrolling region', async () => {
    const { element, fixture } = await render();
    const canvases = [...element.querySelectorAll('.stage canvas')].map(
      (canvas) => (canvas as HTMLElement).dataset['layer'],
    );
    expect(canvases).toEqual(['grid', 'links', 'bars', 'overlay']);
    expect(element.querySelector('.stage')?.getAttribute('aria-hidden')).toBe('true');
    const region = element.querySelector('.scroller');
    expect(region?.getAttribute('role')).toBe('region');
    expect(region?.getAttribute('aria-label')).toBe('Timeline');
    expect(await axeViolations(element)).toEqual([]);

    fixture.destroy();
    expect(element.querySelectorAll('canvas')).toHaveLength(0);
  });

  it('tells how far its rows are scrolled and scrolls them as asked, for the table beside it', async () => {
    const { element, fixture } = await render();
    const scroller = element.querySelector<HTMLElement>('.scroller')!;
    // The test DOM lays nothing out: the scroll offset is a plain value here.
    Object.defineProperty(scroller, 'scrollTop', { value: 0, writable: true });
    const timeline = fixture.componentInstance.timeline();

    timeline.scrollTo(108);
    expect(scroller.scrollTop).toBe(108);
    scroller.dispatchEvent(new Event('scroll'));
    expect(fixture.componentInstance.top()).toBe(108);
    expect(timeline.scrollbarHeight()).toBe(0);
  });
});

/** A 2D context that only counts what it is asked to draw. */
class RecordingPath {
  static shapes = 0;
  static segments = 0;
  static corners: { height: number; corner: number }[] = [];
  moveTo(): void {
    RecordingPath.segments++;
  }
  lineTo(): void {
    /* counted by moveTo */
  }
  closePath(): void {
    /* nothing to count */
  }
  rect(): void {
    /* nothing to count */
  }
  roundRect(_x: number, _y: number, _width: number, height: number, radii: number | number[]): void {
    RecordingPath.shapes++;
    RecordingPath.corners.push({ height, corner: Array.isArray(radii) ? radii[0] : radii });
  }
}

function recordingContext(colors: string[]): CanvasRenderingContext2D {
  const target: Record<string, unknown> = {
    measureText: (text: string) => ({ width: text.length * 6 }),
  };
  return new Proxy(target, {
    get: (object, name: string) => (name in object ? object[name] : () => undefined),
    set: (object, name: string, value) => {
      if (name === 'fillStyle' || name === 'strokeStyle') colors.push(String(value));
      object[name] = value;
      return true;
    },
  }) as unknown as CanvasRenderingContext2D;
}

describe('GanttEngine', () => {
  let colors: string[];
  let painted: string[];

  beforeEach(() => {
    colors = [];
    painted = [];
    RecordingPath.shapes = 0;
    RecordingPath.segments = 0;
    vi.stubGlobal('Path2D', RecordingPath);
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(function (
      this: HTMLCanvasElement,
    ) {
      painted.push(this.dataset['layer'] ?? '');
      return recordingContext(colors);
    } as never);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  /** An engine over a viewport of 1,200 × 600 pixels, scrolled by hand. */
  function engine() {
    const scroller = document.createElement('div');
    const spacer = document.createElement('div');
    const stage = document.createElement('div');
    scroller.append(spacer);
    document.body.append(scroller, stage);
    scroller.style.setProperty('--app-gantt-row-height', '36px');
    let top = 0;
    let left = 0;
    Object.defineProperties(scroller, {
      clientWidth: { value: 1200 },
      clientHeight: { value: 600 },
      scrollTop: { get: () => top, set: (value: number) => (top = value) },
      scrollLeft: { get: () => left, set: (value: number) => (left = value) },
    });
    const gantt = new GanttEngine({ scroller, spacer, stage });
    gantt.setFormat(format);
    const frames: GanttFrame[] = [];
    gantt.onFrame = (frame) => frames.push(frame);
    return { gantt, scroller, frames };
  }

  it('draws only the rows and dependencies in view of 5,000 rows', () => {
    const data = syntheticGantt();
    const { gantt, scroller, frames } = engine();
    gantt.setData(data.rows, data.links, data.today);
    gantt.draw();
    const inView = Math.ceil((600 - GANTT_HEADER_HEIGHT) / 36) + 1;
    expect(frames).toHaveLength(1);
    expect(frames[0].layers).toEqual(['grid', 'links', 'bars', 'overlay']);
    expect(frames[0].rows).toBeLessThanOrEqual(inView);
    expect(frames[0].links).toBeLessThan(100);
    // A bar and its progress at most per row in view.
    expect(RecordingPath.shapes).toBeLessThanOrEqual(2 * inView);

    // Far down and right: still only what is in view.
    scroller.scrollTop = 36 * 3000;
    scroller.scrollLeft = xOf(data.today, gantt.geometry);
    gantt.schedule();
    gantt.draw();
    expect(frames[1].rows).toBeLessThanOrEqual(inView);
    expect(frames[1].links).toBeLessThan(100);
    gantt.destroy();
  });

  it('redraws only the layers a change touches', () => {
    const data = syntheticGantt({ rows: 200, links: 50 });
    const { gantt, frames } = engine();
    gantt.setData(data.rows, data.links, data.today);
    gantt.draw();
    painted.length = 0;
    // A new format changes the header only.
    gantt.setFormat(ganttFormat('fr', { week: (n) => `S${n}`, quarter: (n) => `T${n}` }));
    gantt.draw();
    expect(frames.at(-1)?.layers).toEqual(['grid']);
    expect(painted).toEqual(['grid']);
    // Nothing waiting: nothing drawn.
    gantt.draw();
    expect(frames).toHaveLength(2);
    gantt.destroy();
  });

  it('keeps the day in the middle of the view when the scale changes', () => {
    const data = syntheticGantt({ rows: 200, links: 50 });
    const { gantt, scroller } = engine();
    gantt.setData(data.rows, data.links, data.today);
    gantt.scrollToDay(data.today);
    const middle = (left: number) => gantt.geometry.origin + (left + 600) / gantt.geometry.dayWidth;
    const before = middle(scroller.scrollLeft);
    gantt.setScale('day');
    expect(middle(scroller.scrollLeft)).toBeCloseTo(before, 0);
    gantt.setScale('quarter');
    expect(Math.abs(middle(scroller.scrollLeft) - before)).toBeLessThan(1);
    gantt.destroy();
  });

  /** A mouse event of the pointer at (`x`, `y`), the test DOM having no PointerEvent. */
  function pointer(type: string, x: number, y: number): Event {
    const event = new MouseEvent(type, { clientX: x, clientY: y, button: 0, cancelable: true });
    Object.defineProperties(event, { pointerType: { value: 'mouse' }, pointerId: { value: 1 } });
    return event;
  }

  it('drags an editable bar snapped to days, resizes it by an edge and hands each drop over', () => {
    const { gantt, scroller } = engine();
    const start = dayOf('2027-03-01');
    const end = dayOf('2027-03-05');
    gantt.setScale('day');
    gantt.setData(
      [
        { kind: 'task', start, end, editable: true },
        { kind: 'task', start, end },
      ],
      [],
      null,
    );
    const drops: GanttDrag[] = [];
    gantt.onReschedule = (drag) => drops.push(drag);
    const y = GANTT_HEADER_HEIGHT + 18;
    // On screen: the scale's change scrolled the timeline.
    const body = xOf(start, gantt.geometry) + 64 - scroller.scrollLeft;

    // 70 px at 32 px a day: two days later, the ghost shown, then dropped;
    // busy from the press until the drop is saved or put back (L12-US06).
    expect(gantt.busy).toBe(false);
    scroller.dispatchEvent(pointer('pointerdown', body, y));
    expect(gantt.busy).toBe(true);
    scroller.dispatchEvent(pointer('pointermove', body + 70, y));
    expect(gantt.dragged?.to).toEqual({ start: start + 2, end: end + 2 });
    expect(scroller.style.cursor).toBe('grabbing');
    scroller.dispatchEvent(pointer('pointerup', body + 70, y));
    expect(drops).toEqual([
      { row: 0, mode: 'move', from: { start, end }, to: { start: start + 2, end: end + 2 }, days: 2 },
    ]);
    expect(gantt.dragged).not.toBeNull();
    expect(gantt.busy).toBe(true);
    gantt.clearDrag();
    expect(gantt.dragged).toBeNull();
    expect(gantt.busy).toBe(false);

    // Its right edge: one day longer, a resize.
    const edge = xOf(end + 1, gantt.geometry) - 2 - scroller.scrollLeft;
    scroller.dispatchEvent(pointer('pointermove', edge, y));
    expect(scroller.style.cursor).toBe('ew-resize');
    scroller.dispatchEvent(pointer('pointerdown', edge, y));
    scroller.dispatchEvent(pointer('pointermove', edge + 40, y));
    scroller.dispatchEvent(pointer('pointerup', edge + 40, y));
    expect(drops[1]).toMatchObject({ mode: 'end', to: { start, end: end + 1 }, days: 0 });

    // A click, a read-only row, Escape: nothing dropped.
    scroller.dispatchEvent(pointer('pointerdown', body, y));
    scroller.dispatchEvent(pointer('pointerup', body + 1, y));
    scroller.dispatchEvent(pointer('pointerdown', body, y + 36));
    scroller.dispatchEvent(pointer('pointermove', body + 200, y + 36));
    scroller.dispatchEvent(pointer('pointerup', body + 200, y + 36));
    scroller.dispatchEvent(pointer('pointerdown', body, y));
    scroller.dispatchEvent(pointer('pointermove', body + 200, y));
    scroller.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    expect(gantt.dragged).toBeNull();
    scroller.dispatchEvent(pointer('pointerup', body + 200, y));
    expect(drops).toHaveLength(2);
    gantt.destroy();
  });

  it('draws a dependency from the handle past a row’s end onto another editable row', () => {
    const { gantt, scroller } = engine();
    const start = dayOf('2027-03-01');
    const end = dayOf('2027-03-05');
    gantt.setScale('day');
    const rows: GanttRow[] = [
      { kind: 'task', start, end, editable: true },
      { kind: 'task', start: end + 3, end: end + 7, editable: true },
      { kind: 'task', start: end + 3, end: end + 7 },
      { kind: 'milestone', start: end + 10, end: end + 10, editable: true },
    ];
    gantt.setData(rows, [{ from: 0, to: 3 }], null);
    const links: GanttLink[] = [];
    gantt.onLink = (link) => links.push(link);
    const drops: GanttDrag[] = [];
    gantt.onReschedule = (drag) => drops.push(drag);
    const left = scroller.scrollLeft;
    const rowY = (index: number) => GANTT_HEADER_HEIGHT + 36 * index + 18;
    // The handle: just past the end of the first bar.
    const handle = xOf(end + 1, gantt.geometry) + 6 - left;
    const middleOf = (day: number) => xOf(day, gantt.geometry) + 16 - left;

    scroller.dispatchEvent(pointer('pointermove', handle, rowY(0)));
    expect(scroller.style.cursor).toBe('crosshair');
    scroller.dispatchEvent(pointer('pointerdown', handle, rowY(0)));
    expect(gantt.drawnLink).toEqual({ from: 0, to: null });
    expect(gantt.busy).toBe(true);
    // Over the second bar: its successor; dropped there.
    scroller.dispatchEvent(pointer('pointermove', middleOf(end + 5), rowY(1)));
    expect(gantt.drawnLink).toEqual({ from: 0, to: 1 });
    scroller.dispatchEvent(pointer('pointerup', middleOf(end + 5), rowY(1)));
    expect(links).toEqual([{ from: 0, to: 1 }]);
    expect(gantt.drawnLink).toBeNull();
    expect(gantt.busy).toBe(false);
    expect(drops).toEqual([]);

    // A read-only row, an existing successor, beside any shape, Escape: nothing.
    for (const [x, y] of [
      [middleOf(end + 5), rowY(2)],
      [middleOf(end + 10), rowY(3)],
      [middleOf(end + 30), rowY(1)],
    ]) {
      scroller.dispatchEvent(pointer('pointerdown', handle, rowY(0)));
      scroller.dispatchEvent(pointer('pointermove', x, y));
      expect(gantt.drawnLink?.to).toBeNull();
      scroller.dispatchEvent(pointer('pointerup', x, y));
    }
    scroller.dispatchEvent(pointer('pointerdown', handle, rowY(0)));
    scroller.dispatchEvent(pointer('pointermove', middleOf(end + 5), rowY(1)));
    scroller.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    expect(gantt.drawnLink).toBeNull();
    scroller.dispatchEvent(pointer('pointerup', middleOf(end + 5), rowY(1)));
    expect(links).toHaveLength(1);
    // A read-only row has no handle: its bar's end is only its end.
    const readOnlyHandle = xOf(end + 8, gantt.geometry) + 6 - left;
    scroller.dispatchEvent(pointer('pointermove', readOnlyHandle, rowY(2)));
    expect(scroller.style.cursor).toBe('');
    scroller.dispatchEvent(pointer('pointerdown', readOnlyHandle, rowY(2)));
    expect(gantt.drawnLink).toBeNull();
    gantt.destroy();
  });

  it('snaps a move to whole weeks at the month scale, and new rows clear the ghost', () => {
    const { gantt, scroller } = engine();
    const start = dayOf('2027-03-01');
    gantt.setScale('month');
    const rows: GanttRow[] = [{ kind: 'milestone', start, end: start, editable: true }];
    gantt.setData(rows, [], null);
    const y = GANTT_HEADER_HEIGHT + 18;
    const x = xOf(start, gantt.geometry) + gantt.geometry.dayWidth / 2 - scroller.scrollLeft;
    scroller.dispatchEvent(pointer('pointerdown', x, y));
    scroller.dispatchEvent(pointer('pointermove', x + gantt.geometry.dayWidth * 5, y));
    expect(gantt.dragged).toMatchObject({ mode: 'move', days: 7 });
    gantt.setData(rows, [], null);
    expect(gantt.dragged).toBeNull();
    gantt.destroy();
  });

  it('outlines the row focused with the keyboard, shows a move previewed and brings a row into view', () => {
    const calls: string[] = [];
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(function (this: HTMLCanvasElement) {
      const layer = this.dataset['layer'] ?? '';
      const target: Record<string, unknown> = { measureText: (text: string) => ({ width: text.length * 6 }) };
      return new Proxy(target, {
        get: (object, name: string) =>
          name in object ? object[name] : (...args: unknown[]) => calls.push(`${layer}:${name}:${args.join(',')}`),
        set: (object, name: string, value) => {
          object[name] = value;
          return true;
        },
      }) as unknown as CanvasRenderingContext2D;
    } as never);
    const { gantt, scroller, frames } = engine();
    const start = dayOf('2027-03-01');
    const rows: GanttRow[] = [
      { kind: 'task', start, end: start + 4, editable: true },
      { kind: 'task', start: start + 200, end: start + 204, editable: true },
    ];
    gantt.setScale('day');
    gantt.setData(rows, [], null);
    gantt.draw();
    const outlines = () => calls.filter((call) => call.startsWith('overlay:strokeRect'));

    // Row 1 focused: its band outlined on the overlay only.
    calls.length = 0;
    gantt.setFocus(1);
    gantt.draw();
    expect(frames.at(-1)?.layers).toEqual(['overlay']);
    expect(outlines()).toEqual([`overlay:strokeRect:1,${GANTT_HEADER_HEIGHT + 36 + 1},1198,34`]);
    calls.length = 0;
    gantt.setFocus(null);
    gantt.draw();
    expect(outlines()).toEqual([]);

    // Its bar, 200 days later, is far right: brought into view, a third in.
    scroller.scrollLeft = 0;
    gantt.revealRow(1);
    expect(scroller.scrollLeft).toBe(xOf(start + 200, gantt.geometry) - 400);
    // Already in view: left where it is.
    const left = scroller.scrollLeft;
    gantt.revealRow(1);
    expect(scroller.scrollLeft).toBe(left);

    // A move previewed shows as the ghost, until put back.
    const drag: GanttDrag = { row: 0, mode: 'move', from: { start, end: start + 4 }, to: { start: start + 1, end: start + 5 }, days: 1 };
    gantt.preview(drag);
    expect(gantt.dragged).toEqual(drag);
    expect(gantt.busy).toBe(true);
    gantt.preview(null);
    expect(gantt.dragged).toBeNull();
    expect(gantt.busy).toBe(false);
    gantt.destroy();
  });

  it('rounds the bars as the theme says, and again when it changes', () => {
    const data = syntheticGantt({ rows: 100, links: 0 });
    const { gantt, scroller } = engine();
    gantt.setData(data.rows, data.links, data.today);
    const corners = () => {
      RecordingPath.corners = [];
      gantt.refreshTheme();
      gantt.draw();
      expect(RecordingPath.corners.length).toBeGreaterThan(0);
      return RecordingPath.corners;
    };
    for (const { height, corner } of corners()) expect(corner).toBe(Math.min(height / 2, 6));
    scroller.style.setProperty('--app-gantt-bar-corner', '2px');
    for (const { height, corner } of corners()) expect(corner).toBe(Math.min(height / 2, 2));
    gantt.destroy();
  });

  it('paints with the colors of the theme’s tokens, never its own', () => {
    for (const property of [...Object.values(GANTT_COLORS), ...Object.values(GANTT_FONTS)]) {
      expect(property).toMatch(/^--(mat-sys|app-gantt)-[a-z-]+$/);
    }
    // Every color resolved through the probe is a new one: the canvas
    // gets only those.
    const resolved: string[] = [];
    vi.spyOn(window, 'getComputedStyle').mockImplementation(() => {
      const color = `rgb(${resolved.length}, 0, 0)`;
      resolved.push(color);
      return {
        color,
        font: '12px Roboto',
        getPropertyValue: () => '',
      } as unknown as CSSStyleDeclaration;
    });
    const data = syntheticGantt({ rows: 100, links: 20 });
    const { gantt } = engine();
    gantt.setData(data.rows, data.links, data.today);
    gantt.draw();
    expect(colors.length).toBeGreaterThan(10);
    expect(colors.every((color) => resolved.includes(color))).toBe(true);
    gantt.destroy();
  });
});

describe('syntheticGantt', () => {
  it('makes the benchmark’s 5,000 rows and 2,000 dependencies, the same every time', () => {
    const data = syntheticGantt();
    expect(data.rows).toHaveLength(5000);
    expect(data.links).toHaveLength(2000);
    expect(data.groups).toBe(100);
    expect(syntheticGantt()).toEqual(data);
    expect(syntheticGantt({ seed: 7 })).not.toEqual(data);
  });

  it('spans each project over its tickets, links tickets only, flags early successors', () => {
    const data = syntheticGantt({ rows: 500, links: 300, groupSize: 25 });
    const head = data.rows[25];
    const own = data.rows.slice(26, 50);
    expect(head.kind).toBe('group');
    expect(head.start).toBe(Math.min(...own.map((row) => row.start ?? Infinity)));
    expect(head.end).toBe(Math.max(...own.map((row) => row.end ?? -Infinity)));
    for (const link of data.links) {
      expect(data.rows[link.from].kind).not.toBe('group');
      expect(data.rows[link.to].kind).not.toBe('group');
      expect(link.violated).toBe(
        (data.rows[link.to].start ?? 0) <= (data.rows[link.from].end ?? 0),
      );
    }
    expect(data.links.some((link) => link.violated)).toBe(true);
    expect(data.rows.some((row) => row.kind === 'milestone')).toBe(true);
  });
});
