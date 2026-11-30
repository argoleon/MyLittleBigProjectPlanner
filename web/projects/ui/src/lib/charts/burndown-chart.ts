import { Component, computed, input } from '@angular/core';

/** One day of a burndown: what the ideal line says, and what remained (`null` for days to come). */
export interface BurndownPoint {
  /** A local date, `YYYY-MM-DD`. */
  readonly date: string;
  readonly ideal: number;
  readonly remaining: number | null;
  readonly working: boolean;
}

/** Margins and size of the drawing, in SVG units. */
export interface BurndownFrame {
  readonly width: number;
  readonly height: number;
  readonly left: number;
  readonly right: number;
  readonly top: number;
  readonly bottom: number;
}

export const BURNDOWN_FRAME: BurndownFrame = { width: 640, height: 240, left: 44, right: 16, top: 12, bottom: 28 };

/** Where to draw a burndown: its lines, last point, value ticks and date marks. */
export interface BurndownGeometry {
  /** The `d` of the remaining line (empty when nothing is known yet). */
  readonly remaining: string;
  /** The `d` of the ideal line. */
  readonly ideal: string;
  /** The last point known, emphasized. */
  readonly last: { readonly x: number; readonly y: number } | null;
  /** Horizontal lines: zero, the middle and the top. */
  readonly ticks: readonly { readonly y: number; readonly value: number }[];
  /** Date labels: the first day, the middle one and the last. */
  readonly marks: readonly { readonly x: number; readonly index: number }[];
}

const round = (n: number) => Math.round(n * 100) / 100;

/**
 * The geometry of a burndown starting at `start`: the first point is the
 * sprint's start, then one per day's end; the vertical scale goes from zero
 * to the highest value.
 */
export function burndownGeometry(start: number, days: readonly BurndownPoint[], frame: BurndownFrame = BURNDOWN_FRAME): BurndownGeometry {
  const values = [start, ...days.map((d) => d.ideal), ...days.flatMap((d) => (d.remaining === null ? [] : [d.remaining]))];
  const max = Math.max(...values, 0) || 1;
  const plotWidth = frame.width - frame.left - frame.right;
  const plotHeight = frame.height - frame.top - frame.bottom;
  const x = (i: number) => round(frame.left + (days.length === 0 ? 0 : (plotWidth * i) / days.length));
  const y = (value: number) => round(frame.top + plotHeight * (1 - value / max));
  const line = (points: readonly [number, number][]) => points.map(([px, py], i) => `${i === 0 ? 'M' : 'L'}${px},${py}`).join(' ');

  const known: [number, number][] = [[x(0), y(start)]];
  days.forEach((day, i) => {
    if (day.remaining !== null) known.push([x(i + 1), y(day.remaining)]);
  });
  const ideal: [number, number][] = [[x(0), y(start)], ...days.map((day, i): [number, number] => [x(i + 1), y(day.ideal)])];
  const lastKnown = known.length > 1 ? known[known.length - 1] : null;
  const middle = Math.round(days.length / 2);
  const marks = days.length === 0 ? [] : [...new Set([0, middle, days.length - 1])].map((index) => ({ x: x(index + 1), index }));
  return {
    remaining: known.length > 1 ? line(known) : '',
    ideal: line(ideal),
    last: lastKnown ? { x: lastKnown[0], y: lastKnown[1] } : null,
    ticks: [0, max / 2, max].map((value) => ({ y: y(value), value: round(value) })),
    marks,
  };
}

/** The texts a burndown shows, in the reader's language. */
export interface BurndownLabels {
  /** What the chart says as a whole, to screen readers. */
  readonly summary: string;
  readonly remaining: string;
  readonly ideal: string;
  readonly date: string;
  /** The caption of the table. */
  readonly caption: string;
}

/**
 * The burndown of a sprint (L09-US04): what remained at the end of each
 * day against the ideal line, drawn in SVG with the theme's tokens; or, in
 * `table` view, the same values as a data table. The chart is one image
 * for screen readers, the table their equivalent. Reusable by the board's
 * reports and by dashboard gadgets (L14).
 */
@Component({
  selector: 'ui-burndown-chart',
  template: `
    @if (view() === 'chart') {
      @let g = geometry();
      <svg class="chart" role="img" [attr.aria-label]="labels().summary" [attr.viewBox]="'0 0 ' + frame.width + ' ' + frame.height" preserveAspectRatio="none">
        @for (tick of g.ticks; track $index) {
          <line class="grid" [attr.x1]="frame.left" [attr.x2]="frame.width - frame.right" [attr.y1]="tick.y" [attr.y2]="tick.y" />
          <text class="tick" [attr.x]="frame.left - 6" [attr.y]="tick.y + 4" text-anchor="end">{{ format()(tick.value) }}</text>
        }
        @for (mark of g.marks; track mark.index) {
          <text class="tick" [attr.x]="mark.x" [attr.y]="frame.height - 8" text-anchor="middle">{{ dateLabel()(days()[mark.index].date) }}</text>
        }
        <path class="ideal" [attr.d]="g.ideal" />
        @if (g.remaining) {
          <path class="remaining" [attr.d]="g.remaining" />
        }
        @if (g.last; as last) {
          <circle class="last" [attr.cx]="last.x" [attr.cy]="last.y" r="4" />
        }
      </svg>
      <div class="legend" aria-hidden="true">
        <span class="key remaining-key">{{ labels().remaining }}</span>
        <span class="key ideal-key">{{ labels().ideal }}</span>
      </div>
    } @else {
      <table class="table">
        <caption>{{ labels().caption }}</caption>
        <thead>
          <tr>
            <th scope="col">{{ labels().date }}</th>
            <th scope="col">{{ labels().remaining }}</th>
            <th scope="col">{{ labels().ideal }}</th>
          </tr>
        </thead>
        <tbody>
          @for (day of days(); track day.date) {
            <tr [class.off]="!day.working">
              <th scope="row">{{ dateLabel()(day.date) }}</th>
              <td>{{ day.remaining === null ? '–' : format()(day.remaining) }}</td>
              <td>{{ format()(day.ideal) }}</td>
            </tr>
          }
        </tbody>
      </table>
    }
  `,
  styleUrl: './burndown-chart.scss',
})
export class BurndownChart {
  /** What remained when the sprint started. */
  readonly start = input.required<number>();
  readonly days = input.required<readonly BurndownPoint[]>();
  readonly labels = input.required<BurndownLabels>();
  /** A value as the reader reads it (`20 pts`, `7.5 h`). */
  readonly format = input<(value: number) => string>((value) => String(value));
  /** A date as the reader reads it. */
  readonly dateLabel = input<(date: string) => string>((date) => date);
  readonly view = input<'chart' | 'table'>('chart');

  protected readonly frame = BURNDOWN_FRAME;
  protected readonly geometry = computed(() => burndownGeometry(this.start(), this.days()));
}
