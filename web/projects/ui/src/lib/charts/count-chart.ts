import { Component, computed, input } from '@angular/core';

/** The color of a status category, for counts of statuses. */
export type CountTone = 'todo' | 'progress' | 'done';

/** One value counted. */
export interface CountSlice {
  readonly key: string;
  /** Its name, as the reader reads it. */
  readonly label: string;
  readonly count: number;
  /** Statuses: the color of their category; otherwise the next series color. */
  readonly tone?: CountTone | null;
  /** The values put together ("Others"): drawn in a neutral color. */
  readonly others?: boolean;
}

/** A slice of the ring: its path, color and share. */
export interface PieArc {
  readonly key: string;
  /** The `d` of its path, in a 100 × 100 box. */
  readonly path: string;
  readonly color: string;
  /** Its share of the whole, from 0 to 1. */
  readonly share: number;
}

/** A bar: its length, as a share of the longest, and its color. */
export interface CountBar {
  readonly slice: CountSlice;
  /** From 0 to 100. */
  readonly percent: number;
  readonly color: string;
}

/** Series colors, in order (`--app-chart-*`). */
export const SERIES_COLORS = 8;

/** The token of the color of `slice`, the `index`-th of its chart. */
export function sliceColor(slice: CountSlice, index: number): string {
  if (slice.others) return 'var(--app-chart-others)';
  switch (slice.tone) {
    case 'todo':
      return 'var(--app-status-todo-bar)';
    case 'progress':
      return 'var(--app-status-progress-bar)';
    case 'done':
      return 'var(--app-status-done-bar)';
    default:
      return `var(--app-chart-${(index % SERIES_COLORS) + 1})`;
  }
}

const round = (n: number) => Math.round(n * 1000) / 1000;

/** The bars of `slices`, each as long as its count against the biggest. */
export function countBars(slices: readonly CountSlice[]): CountBar[] {
  const max = Math.max(0, ...slices.map((s) => s.count));
  let series = 0;
  return slices.map((slice) => ({
    slice,
    percent: max === 0 ? 0 : round((slice.count / max) * 100),
    color: sliceColor(slice, slice.tone || slice.others ? 0 : series++),
  }));
}

/** A point of the circle of radius `r` around (50, 50), at `turn` (0 at the top, clockwise). */
function point(turn: number, r: number): string {
  const angle = turn * 2 * Math.PI - Math.PI / 2;
  return `${round(50 + r * Math.cos(angle))},${round(50 + r * Math.sin(angle))}`;
}

/**
 * The ring of `slices` in a 100 × 100 box: one arc per value with a count,
 * from the top, clockwise, between the radii `outer` and `inner`.
 */
export function pieArcs(slices: readonly CountSlice[], outer = 48, inner = 28): PieArc[] {
  const total = slices.reduce((sum, s) => sum + Math.max(0, s.count), 0);
  if (total === 0) return [];
  let start = 0;
  let series = 0;
  const arcs: PieArc[] = [];
  for (const slice of slices) {
    const color = sliceColor(slice, slice.tone || slice.others ? 0 : series++);
    if (slice.count <= 0) continue;
    const share = slice.count / total;
    // A whole ring cannot be one arc: two halves.
    const end = share >= 1 ? start + 0.9999 : start + share;
    const large = end - start > 0.5 ? 1 : 0;
    const path =
      `M${point(start, outer)} A${outer},${outer} 0 ${large} 1 ${point(end, outer)} ` +
      `L${point(end, inner)} A${inner},${inner} 0 ${large} 0 ${point(start, inner)} Z`;
    arcs.push({ key: slice.key, path, color, share: round(share) });
    start = end;
  }
  return arcs;
}

/** The texts of a count chart, in the reader's language. */
export interface CountChartLabels {
  /** What the chart says as a whole, to screen readers. */
  readonly summary: string;
  /** The caption of the table. */
  readonly caption: string;
  /** The header of the values column (the field). */
  readonly value: string;
  /** The header of the counts column. */
  readonly count: string;
}

/**
 * Tickets counted per value of a field (L14-US02): horizontal bars, or a
 * ring with its legend, colored with the theme's tokens (status colors for
 * statuses, series colors otherwise, a neutral one for "Others"); or, in
 * `table` view, the same counts as a data table. The chart is one image for
 * screen readers, the table their equivalent.
 */
@Component({
  selector: 'ui-count-chart',
  templateUrl: './count-chart.html',
  styleUrl: './count-chart.scss',
})
export class CountChart {
  readonly slices = input.required<readonly CountSlice[]>();
  readonly type = input<'bar' | 'pie'>('bar');
  readonly labels = input.required<CountChartLabels>();
  /** A count as the reader reads it. */
  readonly format = input<(value: number) => string>((value) => String(value));
  readonly view = input<'chart' | 'table'>('chart');

  protected readonly bars = computed(() => countBars(this.slices()));
  protected readonly arcs = computed(() => pieArcs(this.slices()));
}
