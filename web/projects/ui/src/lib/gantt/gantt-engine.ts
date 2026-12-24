/**
 * The Gantt's rendering engine (specification §7, L12-US01; ADR 0001):
 * framework-agnostic, it draws a timeline on four stacked canvases over a
 * native scroller, and only what is in view.
 *
 * - The scroller holds an empty spacer as large as the whole timeline, so
 *   that the browser scrolls it (wheel, touch, keyboard, scrollbars);
 *   the canvases stay over its visible part and are redrawn on scroll.
 * - Layers, bottom to top: `grid` (row bands, lines, the header of the
 *   scale), `links` (dependencies), `bars` (summaries, bars, milestones)
 *   and `overlay` (today, and the ghost of a bar dragged): a change
 *   redraws only the layers it touches.
 * - Editable bars are moved by their body and resized by their edges with
 *   a mouse or a pen (touch scrolls), snapped to a day or, at the month
 *   and quarter scales, a week; Escape cancels. A drop is handed to
 *   `onReschedule`, its ghost kept until new data or `clearDrag()`.
 * - A dependency is drawn from the handle past the end of an editable bar
 *   or milestone, shown on hover, onto another one: handed to `onLink`
 *   (L12-US04).
 * - The keyboard layer lives in the screen's table part (L12-US05): the
 *   engine outlines the row it focuses (`setFocus`), shows the ghost of a
 *   move made with the keys (`preview`) and brings a row into view
 *   sideways (`revealRow`).
 * - Only the rows and days in view are drawn, shapes batched in a few
 *   paths; dependencies are kept when they may cross the rows in view.
 * - Colors and fonts come from the theme's tokens (`--mat-sys-*`,
 *   `--app-gantt-*`), read at runtime through a hidden probe so that
 *   `light-dark()` and nested variables resolve; they are read again
 *   when the color scheme or the application's theme changes.
 * - Canvases are sized in device pixels for a sharp rendering.
 */
import {
  GANTT_DRAG_THRESHOLD,
  GanttDrag,
  GanttDragMode,
  dragMode,
  dragOf,
  snapDays,
  snappedDays,
} from './gantt-drag';
import { connectTarget, connectable, connectorAt, connectorBox } from './gantt-connect';
import {
  GanttBox,
  GanttLink,
  GanttMetrics,
  GanttRow,
  GanttSpan,
  hitTest,
  linkInRows,
  linkRoute,
  shapeBox,
  visibleDays,
  visibleRows,
  xOf,
} from './gantt-geometry';
import {
  Day,
  GanttFormat,
  GanttScale,
  GanttTick,
  SCALE_UNITS,
  dayWidth,
  tickLabel,
  ganttTicks,
  timelineRange,
} from './gantt-time';
import { THEME_ATTRIBUTES } from '../theming/theme.service';

/** The canvases, bottom to top. */
export type GanttLayer = 'grid' | 'links' | 'bars' | 'overlay';

export const GANTT_LAYERS: readonly GanttLayer[] = ['grid', 'links', 'bars', 'overlay'];

/** The height of the scale's header: two rows. */
export const GANTT_HEADER_HEIGHT = 48;

/** What a frame drew, for the benchmark. */
export interface GanttFrame {
  /** How long drawing took, in milliseconds. */
  readonly ms: number;
  readonly layers: readonly GanttLayer[];
  /** The rows in view, and the dependencies drawn. */
  readonly rows: number;
  readonly links: number;
}

/** The theme's custom properties of the timeline's colors (`--mat-sys-*` and `--app-gantt-*` only). */
export const GANTT_COLORS = {
  surface: '--mat-sys-surface',
  groupBand: '--mat-sys-surface-container-low',
  grid: '--app-gantt-grid',
  text: '--mat-sys-on-surface',
  textVariant: '--mat-sys-on-surface-variant',
  bar: '--app-gantt-bar',
  progress: '--app-gantt-bar-progress',
  summary: '--app-gantt-summary',
  milestone: '--app-gantt-milestone',
  link: '--app-gantt-dependency',
  violation: '--app-gantt-violation',
  violationContainer: '--app-gantt-violation-container',
  today: '--app-gantt-today',
  ghost: '--app-gantt-ghost',
  focus: '--app-gantt-focus',
} as const;

/** The theme's custom properties of the header's fonts: the upper row, the lower one. */
export const GANTT_FONTS = {
  upperFont: '--mat-sys-label-large',
  lowerFont: '--mat-sys-label-small',
} as const;

/** The colors and fonts of the timeline, resolved from the theme. */
export type GanttTheme = Readonly<
  Record<keyof typeof GANTT_COLORS | keyof typeof GANTT_FONTS, string>
>;

/** The theme, read through `probe`: a hidden element of the page. */
export function readGanttTheme(probe: HTMLElement): GanttTheme {
  const theme: Record<string, string> = {};
  for (const [name, property] of Object.entries(GANTT_COLORS)) {
    probe.style.color = `var(${property})`;
    theme[name] = getComputedStyle(probe).color;
  }
  for (const [name, property] of Object.entries(GANTT_FONTS)) {
    probe.style.font = `var(${property})`;
    theme[name] = getComputedStyle(probe).font;
  }
  return theme as GanttTheme;
}

/** A size token of the theme, in pixels (`fallback` if it is missing). */
function sizeToken(element: HTMLElement, name: string, fallback: number): number {
  const value = parseFloat(getComputedStyle(element).getPropertyValue(name));
  return Number.isFinite(value) && value > 0 ? value : fallback;
}

/** The elements an engine draws in. */
export interface GanttElements {
  /** Scrolls the timeline; its size is the viewport. */
  readonly scroller: HTMLElement;
  /** Sized as the whole timeline, inside the scroller. */
  readonly spacer: HTMLElement;
  /** Over the scroller's visible part: receives the canvases. */
  readonly stage: HTMLElement;
}

/** A press on a bar: its row, what it drags, where it started (content x) and the pointer now. */
interface Press {
  readonly row: number;
  readonly mode: GanttDragMode;
  readonly x: number;
  clientX: number;
  clientY: number;
  /** Moved past the threshold. */
  dragging: boolean;
}

/** A dependency being drawn: from its row's handle to the pointer (content point), over `target` if it may end there. */
interface Linking {
  readonly from: number;
  x: number;
  y: number;
  clientX: number;
  clientY: number;
  target: number | null;
}

/** The pointer's cursor over what `mode` drags, or a handle (`'link'`). */
function cursorOf(mode: GanttDragMode | 'link' | null, dragging: boolean): string {
  if (mode === null) return '';
  if (mode === 'link') return 'crosshair';
  if (mode === 'move') return dragging ? 'grabbing' : 'grab';
  return 'ew-resize';
}

/** What a frame needs to know of the viewport. */
interface View {
  readonly width: number;
  readonly height: number;
  readonly scrollTop: number;
  readonly scrollLeft: number;
  readonly rows: GanttSpan;
  readonly days: GanttSpan;
}

export class GanttEngine {
  private rows: readonly GanttRow[] = [];
  private links: readonly GanttLink[] = [];
  /** The rows a violated dependency leads to. */
  private violatedRows = new Set<number>();
  private scale: GanttScale = 'week';
  private today: Day | null = null;
  private format: GanttFormat | null = null;
  private rowHeight = 36;
  private weekWidth = 48;
  private metrics: GanttMetrics = { rowHeight: 36, dayWidth: 48 / 7, origin: 0 };
  private theme: GanttTheme | null = null;
  private barCorner = 6;
  private readonly canvases = new Map<GanttLayer, HTMLCanvasElement>();
  private readonly probe: HTMLElement;
  private readonly dirty = new Set<GanttLayer>();
  private readonly labels = new Map<string, string>();
  private size = { width: 0, height: 0, ratio: 0 };
  private frame = 0;
  private readonly cleanups: (() => void)[] = [];
  /** The press on a bar, until it is released. */
  private press: Press | null = null;
  /** The bar dragged, or dropped and waiting to be saved. */
  private ghost: GanttDrag | null = null;
  /** The dependency being drawn. */
  private linking: Linking | null = null;
  /** The row under the pointer whose handle shows. */
  private hovered: number | null = null;
  /** The row focused with the keyboard, outlined (L12-US05). */
  private focused: number | null = null;

  /** Called after every frame drawn: the benchmark's probe. */
  onFrame: ((frame: GanttFrame) => void) | null = null;
  /** Called when a bar is dropped at other dates. */
  onReschedule: ((drag: GanttDrag) => void) | null = null;
  /** Called when a dependency is drawn from a row onto another. */
  onLink: ((link: GanttLink) => void) | null = null;

  constructor(private readonly elements: GanttElements) {
    const { scroller, stage } = elements;
    for (const layer of GANTT_LAYERS) {
      const canvas = document.createElement('canvas');
      canvas.dataset['layer'] = layer;
      canvas.style.position = 'absolute';
      canvas.style.inset = '0 auto auto 0';
      canvas.style.pointerEvents = 'none';
      stage.appendChild(canvas);
      this.canvases.set(layer, canvas);
    }
    this.probe = document.createElement('span');
    this.probe.style.position = 'absolute';
    this.probe.style.visibility = 'hidden';
    stage.appendChild(this.probe);
    this.readSizes();

    const scroll = () => {
      // Scrolled while dragging: the pointer is over other days.
      if (this.press) this.follow(this.press.clientX, this.press.clientY);
      if (this.linking) this.followLink(this.linking.clientX, this.linking.clientY);
      this.schedule();
    };
    scroller.addEventListener('scroll', scroll, { passive: true });
    this.cleanups.push(() => scroller.removeEventListener('scroll', scroll));
    this.listen(scroller);
    if (typeof ResizeObserver !== 'undefined') {
      const resize = new ResizeObserver(() => this.schedule());
      resize.observe(scroller);
      this.cleanups.push(() => resize.disconnect());
    }
    // The theme may switch between light and dark, by the system…
    const repaint = () => this.refreshTheme();
    const scheme = window.matchMedia?.('(prefers-color-scheme: dark)');
    scheme?.addEventListener?.('change', repaint);
    this.cleanups.push(() => scheme?.removeEventListener?.('change', repaint));
    // …or by the application's setting.
    if (typeof MutationObserver !== 'undefined') {
      const theme = new MutationObserver(repaint);
      theme.observe(document.documentElement, {
        attributes: true,
        attributeFilter: THEME_ATTRIBUTES,
      });
      this.cleanups.push(() => theme.disconnect());
    }
    // Header labels are measured with the theme's font, once loaded.
    document.fonts?.ready.then(() => this.refreshTheme());
  }

  /** The rows, top to bottom, their dependencies, and today (none: no today line). */
  setData(rows: readonly GanttRow[], links: readonly GanttLink[], today: Day | null): void {
    this.rows = rows;
    this.ghost = null;
    this.press = null;
    this.linking = null;
    this.hovered = null;
    this.links = links;
    this.today = today;
    this.violatedRows = new Set(links.filter((link) => link.violated).map((link) => link.to));
    this.layout();
  }

  /** Changes the scale, the day at the middle of the view kept there. */
  setScale(scale: GanttScale): void {
    if (scale === this.scale) return;
    const scroller = this.elements.scroller;
    const middle =
      this.metrics.origin +
      (scroller.scrollLeft + scroller.clientWidth / 2) / this.metrics.dayWidth;
    this.scale = scale;
    this.labels.clear();
    this.layout();
    scroller.scrollLeft = Math.max(
      0,
      (middle - this.metrics.origin) * this.metrics.dayWidth - scroller.clientWidth / 2,
    );
  }

  /** How header labels read. */
  setFormat(format: GanttFormat): void {
    this.format = format;
    this.labels.clear();
    this.schedule(['grid']);
  }

  /** Scrolls so that `day` shows a third into the view. */
  scrollToDay(day: Day): void {
    const scroller = this.elements.scroller;
    scroller.scrollLeft = Math.max(0, xOf(day, this.metrics) - scroller.clientWidth / 3);
  }

  /** Outlines the row `index`, focused with the keyboard (none: no outline). */
  setFocus(index: number | null): void {
    if (index === this.focused) return;
    this.focused = index;
    this.schedule(['overlay']);
  }

  /**
   * Scrolls the timeline sideways so that the shape of row `index` shows,
   * when it is out of view: its start a third into the view.
   */
  revealRow(index: number): void {
    const row = this.rows[index];
    const box = row && shapeBox(row, index, this.metrics);
    if (!box) return;
    const scroller = this.elements.scroller;
    const left = scroller.scrollLeft;
    if (box.x >= left && box.x + Math.min(box.width, scroller.clientWidth) <= left + scroller.clientWidth) return;
    scroller.scrollLeft = Math.max(0, box.x - scroller.clientWidth / 3);
  }

  /** Shows `drag` as if a bar were dragged, from the keyboard (none: puts it back). */
  preview(drag: GanttDrag | null): void {
    this.press = null;
    this.ghost = drag;
    this.schedule(['overlay']);
  }

  /** The geometry in use. */
  get geometry(): GanttMetrics {
    return this.metrics;
  }

  /** Reads the theme's colors, fonts and sizes again, and redraws. */
  refreshTheme(): void {
    this.theme = null;
    this.readSizes();
    this.layout();
  }

  /** Draws the `layers` on the next frame. */
  schedule(layers: readonly GanttLayer[] = GANTT_LAYERS): void {
    for (const layer of layers) this.dirty.add(layer);
    if (this.frame) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = 0;
      this.draw();
    });
  }

  /** Draws the layers waiting, now. */
  draw(): void {
    const started = performance.now();
    const { scroller } = this.elements;
    const width = scroller.clientWidth;
    const height = scroller.clientHeight;
    if (width === 0 || height === 0 || this.dirty.size === 0) return;
    const ratio = window.devicePixelRatio || 1;
    if (width !== this.size.width || height !== this.size.height || ratio !== this.size.ratio) {
      this.size = { width, height, ratio };
      for (const canvas of this.canvases.values()) {
        canvas.width = Math.round(width * ratio);
        canvas.height = Math.round(height * ratio);
        canvas.style.width = `${width}px`;
        canvas.style.height = `${height}px`;
      }
      for (const layer of GANTT_LAYERS) this.dirty.add(layer);
    }
    this.theme ??= readGanttTheme(this.probe);
    const view: View = {
      width,
      height,
      scrollTop: scroller.scrollTop,
      scrollLeft: scroller.scrollLeft,
      rows: visibleRows(
        scroller.scrollTop,
        height - GANTT_HEADER_HEIGHT,
        this.rowHeight,
        this.rows.length,
      ),
      days: visibleDays(scroller.scrollLeft, width, this.metrics),
    };
    const layers = GANTT_LAYERS.filter((layer) => this.dirty.has(layer));
    this.dirty.clear();
    let links = 0;
    for (const layer of layers) {
      const context = this.canvases.get(layer)?.getContext('2d');
      if (!context) continue;
      context.setTransform(ratio, 0, 0, ratio, 0, 0);
      context.clearRect(0, 0, width, height);
      if (layer === 'grid') this.drawGrid(context, view, this.theme);
      else if (layer === 'links') links = this.drawLinks(context, view, this.theme);
      else if (layer === 'bars') this.drawBars(context, view, this.theme);
      else this.drawOverlay(context, view, this.theme);
    }
    this.onFrame?.({
      ms: performance.now() - started,
      layers,
      rows: Math.max(0, view.rows.last - view.rows.first + 1),
      links,
    });
  }

  /** The bar dragged or dropped, if any. */
  get dragged(): GanttDrag | null {
    return this.ghost;
  }

  /** The dependency being drawn: its row, and the row it would end on. */
  get drawnLink(): { from: number; to: number | null } | null {
    return this.linking && { from: this.linking.from, to: this.linking.target };
  }

  /**
   * A gesture in progress: a bar pressed or dragged, a ghost dropped or
   * previewed not yet saved, a dependency being drawn. New data would
   * interrupt it (L12-US06: a remote change waits for it to end).
   */
  get busy(): boolean {
    return this.press !== null || this.ghost !== null || this.linking !== null;
  }

  /** Puts a dropped bar back: its ghost goes. */
  clearDrag(): void {
    this.press = null;
    if (!this.ghost) return;
    this.ghost = null;
    this.schedule(['overlay']);
  }

  /** Stops listening and removes the canvases. */
  destroy(): void {
    cancelAnimationFrame(this.frame);
    for (const cleanup of this.cleanups) cleanup();
    for (const canvas of this.canvases.values()) canvas.remove();
    this.probe.remove();
  }

  /** Follows the pointer over the scroller: hover, press, drag and drop. */
  private listen(scroller: HTMLElement): void {
    const capture = (event: PointerEvent) => {
      try {
        // Keeps the pointer's events while it leaves the timeline.
        scroller.setPointerCapture(event.pointerId);
      } catch {
        // No such active pointer (a synthetic event): followed while over it.
      }
    };
    const down = (event: PointerEvent) => {
      if (event.button !== 0 || event.pointerType === 'touch') return;
      const point = this.contentPoint(event.clientX, event.clientY);
      const handle = point && connectorAt(point.x, point.y, this.rows, this.metrics);
      if (point && handle !== null) {
        event.preventDefault();
        capture(event);
        this.ghost = null;
        this.linking = {
          from: handle,
          x: point.x,
          y: point.y,
          clientX: event.clientX,
          clientY: event.clientY,
          target: null,
        };
        scroller.style.cursor = cursorOf('link', true);
        this.schedule(['overlay']);
        return;
      }
      const hit = point && hitTest(point.x, point.y, this.rows, this.metrics);
      const mode = dragMode(hit, hit ? this.rows[hit.row] : undefined);
      if (!hit || !mode || !point) return;
      event.preventDefault();
      capture(event);
      this.ghost = null;
      this.press = {
        row: hit.row,
        mode,
        x: point.x,
        clientX: event.clientX,
        clientY: event.clientY,
        dragging: false,
      };
    };
    const move = (event: PointerEvent) => {
      if (this.press) {
        this.follow(event.clientX, event.clientY);
        return;
      }
      if (this.linking) {
        this.followLink(event.clientX, event.clientY);
        return;
      }
      if (event.pointerType === 'touch') return;
      const point = this.contentPoint(event.clientX, event.clientY);
      const hit = point && hitTest(point.x, point.y, this.rows, this.metrics);
      const onHandle =
        point !== null && connectorAt(point.x, point.y, this.rows, this.metrics) !== null;
      scroller.style.cursor = onHandle
        ? cursorOf('link', false)
        : cursorOf(dragMode(hit, hit ? this.rows[hit.row] : undefined), false);
      this.hover(hit && connectable(this.rows[hit.row]) ? hit.row : null);
    };
    const leave = () => {
      if (!this.press && !this.linking) this.hover(null);
    };
    const up = (event: PointerEvent) => {
      const linking = this.linking;
      if (linking) {
        this.followLink(event.clientX, event.clientY);
        this.endLink();
        if (linking.target !== null) this.onLink?.({ from: linking.from, to: linking.target });
        return;
      }
      const press = this.press;
      if (!press) return;
      this.follow(event.clientX, event.clientY);
      this.press = null;
      scroller.style.cursor = '';
      if (press.dragging && this.ghost) this.onReschedule?.(this.ghost);
      else this.clearDrag();
    };
    const cancel = () => {
      if (this.linking) {
        this.endLink();
        return;
      }
      if (!this.press) return;
      scroller.style.cursor = '';
      this.clearDrag();
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && (this.press || this.linking)) cancel();
    };
    scroller.addEventListener('pointerdown', down);
    scroller.addEventListener('pointermove', move);
    scroller.addEventListener('pointerup', up);
    scroller.addEventListener('pointercancel', cancel);
    scroller.addEventListener('pointerleave', leave);
    scroller.addEventListener('keydown', escape);
    this.cleanups.push(() => {
      scroller.removeEventListener('pointerdown', down);
      scroller.removeEventListener('pointermove', move);
      scroller.removeEventListener('pointerup', up);
      scroller.removeEventListener('pointercancel', cancel);
      scroller.removeEventListener('pointerleave', leave);
      scroller.removeEventListener('keydown', escape);
    });
  }

  /** The press follows the pointer at (`clientX`, `clientY`): the ghost moves, snapped. */
  private follow(clientX: number, clientY: number): void {
    const press = this.press;
    if (!press) return;
    press.clientX = clientX;
    press.clientY = clientY;
    const point = this.contentPoint(clientX, clientY, true);
    if (!point) return;
    const dx = point.x - press.x;
    if (!press.dragging && Math.abs(dx) < GANTT_DRAG_THRESHOLD) return;
    press.dragging = true;
    this.elements.scroller.style.cursor = cursorOf(press.mode, true);
    const row = this.rows[press.row];
    const days = snappedDays(dx, this.metrics.dayWidth, snapDays(this.scale));
    const ghost = row ? dragOf(row, press.row, press.mode, days) : null;
    if (ghost?.to.start === this.ghost?.to.start && ghost?.to.end === this.ghost?.to.end) return;
    this.ghost = ghost;
    this.schedule(['overlay']);
  }

  /** The dependency being drawn follows the pointer at (`clientX`, `clientY`): its line, its target. */
  private followLink(clientX: number, clientY: number): void {
    const linking = this.linking;
    if (!linking) return;
    linking.clientX = clientX;
    linking.clientY = clientY;
    const point = this.contentPoint(clientX, clientY, true);
    if (!point) return;
    linking.x = point.x;
    linking.y = point.y;
    const hit = hitTest(point.x, point.y, this.rows, this.metrics);
    linking.target = connectTarget(hit, linking.from, this.rows, this.links);
    this.schedule(['overlay']);
  }

  /** Stops drawing a dependency. */
  private endLink(): void {
    this.linking = null;
    this.elements.scroller.style.cursor = '';
    this.schedule(['overlay']);
  }

  /** Shows the handle of the row `row` (none: hides it). */
  private hover(row: number | null): void {
    if (row === this.hovered) return;
    this.hovered = row;
    this.schedule(['overlay']);
  }

  /**
   * The point (`clientX`, `clientY`) in content coordinates; null over the
   * header, unless `anywhere`.
   */
  private contentPoint(
    clientX: number,
    clientY: number,
    anywhere = false,
  ): { x: number; y: number } | null {
    const { scroller } = this.elements;
    const rect = scroller.getBoundingClientRect();
    const y = clientY - rect.top - GANTT_HEADER_HEIGHT;
    if (y < 0 && !anywhere) return null;
    return { x: clientX - rect.left + scroller.scrollLeft, y: y + scroller.scrollTop };
  }

  private readSizes(): void {
    this.rowHeight = sizeToken(this.elements.scroller, '--app-gantt-row-height', 36);
    this.weekWidth = sizeToken(this.elements.scroller, '--app-gantt-week-width', 48);
    this.barCorner = sizeToken(this.elements.scroller, '--app-gantt-bar-corner', 6);
  }

  /** The metrics and the size of the timeline, from the rows and the scale. */
  private layout(): void {
    const today = this.today ?? this.rows.find((row) => row.start !== null)?.start ?? 0;
    const range = timelineRange(this.rows, today, this.scale);
    this.metrics = {
      rowHeight: this.rowHeight,
      dayWidth: dayWidth(this.scale, this.weekWidth),
      origin: range.start,
    };
    this.elements.spacer.style.width = `${xOf(range.end, this.metrics)}px`;
    this.elements.spacer.style.height = `${GANTT_HEADER_HEIGHT + this.rows.length * this.rowHeight}px`;
    this.schedule();
  }

  /** The y on screen of the top of row `index`. */
  private rowY(index: number, view: View): number {
    return GANTT_HEADER_HEIGHT + index * this.rowHeight - view.scrollTop;
  }

  private label(tick: GanttTick, upper: boolean): string {
    const key = `${upper ? 'u' : 'l'}${tick.unit}${tick.start}`;
    let label = this.labels.get(key);
    if (label === undefined) {
      label = this.format ? tickLabel(tick, this.format, upper) : '';
      this.labels.set(key, label);
    }
    return label;
  }

  private drawGrid(context: CanvasRenderingContext2D, view: View, theme: GanttTheme): void {
    const { width, height, rows, days, scrollLeft } = view;
    context.fillStyle = theme.surface;
    context.fillRect(0, 0, width, height);

    // The bands of the projects' summary rows, and the row lines.
    context.fillStyle = theme.groupBand;
    for (let r = rows.first; r <= rows.last; r++) {
      if (this.rows[r].kind === 'group')
        context.fillRect(0, this.rowY(r, view), width, this.rowHeight);
    }
    context.strokeStyle = theme.grid;
    context.lineWidth = 1;
    context.beginPath();
    for (let r = rows.first; r <= rows.last; r++) {
      const y = Math.round(this.rowY(r + 1, view)) - 0.5;
      context.moveTo(0, y);
      context.lineTo(width, y);
    }
    // A line at the start of every column of the lower header row.
    const { lower, upper } = SCALE_UNITS[this.scale];
    const lowerTicks = ganttTicks(lower, days.first, days.last);
    for (const tick of lowerTicks) {
      const x = Math.round(xOf(tick.start, this.metrics) - scrollLeft) + 0.5;
      context.moveTo(x, GANTT_HEADER_HEIGHT / 2);
      context.lineTo(x, height);
    }
    context.stroke();

    // The header, over the rows.
    const half = GANTT_HEADER_HEIGHT / 2;
    context.fillStyle = theme.surface;
    context.fillRect(0, 0, width, GANTT_HEADER_HEIGHT);
    context.textBaseline = 'middle';
    context.font = theme.upperFont;
    context.fillStyle = theme.text;
    context.textAlign = 'left';
    context.beginPath();
    for (const tick of ganttTicks(upper, days.first, days.last)) {
      const start = xOf(tick.start, this.metrics) - scrollLeft;
      const end = xOf(tick.end, this.metrics) - scrollLeft;
      const x = Math.round(start) + 0.5;
      context.moveTo(x, 0);
      context.lineTo(x, half);
      // The label stays in view while its month or year is.
      const text = this.label(tick, true);
      const textWidth = context.measureText(text).width;
      const left = Math.min(Math.max(start, 0) + 8, end - textWidth - 8);
      if (left >= start + 4) context.fillText(text, left, half / 2);
    }
    context.font = theme.lowerFont;
    context.fillStyle = theme.textVariant;
    context.textAlign = 'center';
    for (const tick of lowerTicks) {
      const start = xOf(tick.start, this.metrics) - scrollLeft;
      const columnWidth = xOf(tick.end, this.metrics) - xOf(tick.start, this.metrics);
      const text = this.label(tick, false);
      if (context.measureText(text).width <= columnWidth - 4)
        context.fillText(text, start + columnWidth / 2, half + half / 2);
    }
    context.moveTo(0, Math.round(half) + 0.5);
    context.lineTo(width, Math.round(half) + 0.5);
    context.moveTo(0, GANTT_HEADER_HEIGHT - 0.5);
    context.lineTo(width, GANTT_HEADER_HEIGHT - 0.5);
    context.stroke();
  }

  /** Clips to the rows, under the header. */
  private clipBody(context: CanvasRenderingContext2D, view: View): void {
    context.beginPath();
    context.rect(0, GANTT_HEADER_HEIGHT, view.width, view.height - GANTT_HEADER_HEIGHT);
    context.clip();
  }

  /** The box of row `index` on screen, or null without one. */
  private screenBox(index: number, view: View): GanttBox | null {
    const box = shapeBox(this.rows[index], index, this.metrics);
    if (!box) return null;
    return {
      x: box.x - view.scrollLeft,
      y: box.y + GANTT_HEADER_HEIGHT - view.scrollTop,
      width: box.width,
      height: box.height,
    };
  }

  private drawLinks(context: CanvasRenderingContext2D, view: View, theme: GanttTheme): number {
    context.save();
    this.clipBody(context, view);
    const lines = new Path2D();
    const heads = new Path2D();
    const violatedLines = new Path2D();
    const violatedHeads = new Path2D();
    let drawn = 0;
    for (const link of this.links) {
      if (!linkInRows(link, view.rows)) continue;
      const from = this.screenBox(link.from, view);
      const to = this.screenBox(link.to, view);
      if (!from || !to) continue;
      const route = linkRoute(from, to);
      let left = Infinity;
      let right = -Infinity;
      for (let i = 0; i < route.length; i += 2) {
        left = Math.min(left, route[i]);
        right = Math.max(right, route[i]);
      }
      if (right < 0 || left > view.width) continue;
      const line = link.violated ? violatedLines : lines;
      line.moveTo(Math.round(route[0]) + 0.5, Math.round(route[1]) + 0.5);
      for (let i = 2; i < route.length; i += 2)
        line.lineTo(Math.round(route[i]) + 0.5, Math.round(route[i + 1]) + 0.5);
      const tipX = route[route.length - 2];
      const tipY = Math.round(route[route.length - 1]) + 0.5;
      const head = link.violated ? violatedHeads : heads;
      head.moveTo(tipX, tipY);
      head.lineTo(tipX - 6, tipY - 4);
      head.lineTo(tipX - 6, tipY + 4);
      head.closePath();
      drawn++;
    }
    context.lineWidth = 1;
    context.strokeStyle = theme.link;
    context.fillStyle = theme.link;
    context.stroke(lines);
    context.fill(heads);
    // Violated ones over the others, thicker.
    context.lineWidth = 2;
    context.strokeStyle = theme.violation;
    context.fillStyle = theme.violation;
    context.stroke(violatedLines);
    context.fill(violatedHeads);
    context.restore();
    return drawn;
  }

  private drawBars(context: CanvasRenderingContext2D, view: View, theme: GanttTheme): void {
    context.save();
    this.clipBody(context, view);
    const summaries = new Path2D();
    const bars = new Path2D();
    const done = new Path2D();
    const violated = new Path2D();
    const milestones = new Path2D();
    for (let r = view.rows.first; r <= view.rows.last; r++) {
      const row = this.rows[r];
      const box = this.screenBox(r, view);
      if (!box || box.x + box.width < 0 || box.x > view.width) continue;
      const radius = Math.min(box.height / 2, this.barCorner);
      if (row.kind === 'group') {
        summaries.roundRect(box.x, box.y, box.width, box.height, radius);
      } else if (row.kind === 'milestone') {
        const cx = box.x + box.width / 2;
        const cy = box.y + box.height / 2;
        milestones.moveTo(cx, box.y);
        milestones.lineTo(box.x + box.width, cy);
        milestones.lineTo(cx, box.y + box.height);
        milestones.lineTo(box.x, cy);
        milestones.closePath();
      } else {
        (this.violatedRows.has(r) ? violated : bars).roundRect(
          box.x,
          box.y,
          box.width,
          box.height,
          radius,
        );
        const progress = Math.min(Math.max(row.progress ?? 0, 0), 1);
        if (progress > 0) {
          const width = box.width * progress;
          done.roundRect(
            box.x,
            box.y,
            width,
            box.height,
            progress < 1 ? [radius, 0, 0, radius] : radius,
          );
        }
      }
    }
    context.fillStyle = theme.summary;
    context.fill(summaries);
    context.fillStyle = theme.bar;
    context.fill(bars);
    context.fillStyle = theme.violationContainer;
    context.fill(violated);
    context.fillStyle = theme.progress;
    context.fill(done);
    context.lineWidth = 2;
    context.strokeStyle = theme.violation;
    context.stroke(violated);
    context.fillStyle = theme.milestone;
    context.fill(milestones);
    context.restore();
  }

  private drawOverlay(context: CanvasRenderingContext2D, view: View, theme: GanttTheme): void {
    if (this.today !== null && this.today >= view.days.first && this.today <= view.days.last) {
      const x = Math.round(
        xOf(this.today, this.metrics) + this.metrics.dayWidth / 2 - view.scrollLeft,
      );
      context.fillStyle = theme.today;
      context.fillRect(x - 1, GANTT_HEADER_HEIGHT / 2, 2, view.height - GANTT_HEADER_HEIGHT / 2);
    }
    this.drawFocus(context, view, theme);
    this.drawGhost(context, view, theme);
    this.drawLinking(context, view, theme);
  }

  /** The row focused with the keyboard: an outline around its whole band. */
  private drawFocus(context: CanvasRenderingContext2D, view: View, theme: GanttTheme): void {
    const index = this.focused;
    if (index === null || index < view.rows.first || index > view.rows.last) return;
    context.save();
    this.clipBody(context, view);
    context.lineWidth = 2;
    context.strokeStyle = theme.focus;
    context.strokeRect(1, this.rowY(index, view) + 1, view.width - 2, this.rowHeight - 2);
    context.restore();
  }

  /**
   * The handle of the row under the pointer, and the dependency being
   * drawn: a dashed line from its row's handle to the pointer, its
   * possible successor outlined.
   */
  private drawLinking(context: CanvasRenderingContext2D, view: View, theme: GanttTheme): void {
    const linking = this.linking;
    const row = linking ? linking.from : this.press ? null : this.hovered;
    const handle = row === null ? null : connectorBox(this.rows[row], row, this.metrics);
    if (row === null || !handle) return;
    const top = GANTT_HEADER_HEIGHT - view.scrollTop;
    const cx = handle.x + handle.width / 2 - view.scrollLeft;
    const cy = handle.y + handle.height / 2 + top;
    context.save();
    this.clipBody(context, view);
    context.fillStyle = theme.link;
    context.beginPath();
    context.arc(cx, cy, 4, 0, 2 * Math.PI);
    context.fill();
    if (linking) {
      context.setLineDash([4, 3]);
      context.lineWidth = 2;
      context.strokeStyle = theme.ghost;
      context.beginPath();
      context.moveTo(cx, cy);
      context.lineTo(linking.x - view.scrollLeft, linking.y + top);
      context.stroke();
      const target = linking.target === null ? null : this.screenBox(linking.target, view);
      if (target) {
        context.beginPath();
        context.roundRect(target.x - 3, target.y - 3, target.width + 6, target.height + 6, this.barCorner);
        context.stroke();
      }
    }
    context.restore();
  }

  /** The bar dragged at its new dates: a dashed outline over the rows. */
  private drawGhost(context: CanvasRenderingContext2D, view: View, theme: GanttTheme): void {
    const ghost = this.ghost;
    const row = ghost && this.rows[ghost.row];
    if (!ghost || !row) return;
    const box = shapeBox(
      { ...row, start: ghost.to.start, end: ghost.to.end },
      ghost.row,
      this.metrics,
    );
    if (!box) return;
    const x = box.x - view.scrollLeft;
    const y = box.y + GANTT_HEADER_HEIGHT - view.scrollTop;
    context.save();
    this.clipBody(context, view);
    const path = new Path2D();
    if (row.kind === 'milestone') {
      const cx = x + box.width / 2;
      const cy = y + box.height / 2;
      path.moveTo(cx, y);
      path.lineTo(x + box.width, cy);
      path.lineTo(cx, y + box.height);
      path.lineTo(x, cy);
      path.closePath();
    } else {
      path.roundRect(x, y, box.width, box.height, Math.min(box.height / 2, this.barCorner));
    }
    context.setLineDash([4, 3]);
    context.lineWidth = 2;
    context.strokeStyle = theme.ghost;
    context.stroke(path);
    context.restore();
  }
}
