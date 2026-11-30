import { Component, computed, input } from '@angular/core';

/** One sprint of a velocity chart. */
export interface VelocityBar {
  readonly id: string;
  /** Its name, as the reader reads it. */
  readonly label: string;
  /** Its estimates; `null` when not comparable (estimated in another unit). */
  readonly committed: number | null;
  readonly completed: number | null;
  /** Why it has no estimates, shown in the table (`Estimated in points`). */
  readonly note?: string | null;
}

/** Margins and size of the drawing, in SVG units. */
export interface VelocityFrame {
  readonly width: number;
  readonly height: number;
  readonly left: number;
  readonly right: number;
  readonly top: number;
  readonly bottom: number;
}

export const VELOCITY_FRAME: VelocityFrame = { width: 640, height: 240, left: 44, right: 16, top: 12, bottom: 28 };

/** A rectangle of the chart. */
export interface VelocityRect {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

/** Where to draw one sprint: its two bars (when comparable) and its label. */
export interface VelocityGroup {
  readonly committed: VelocityRect | null;
  readonly completed: VelocityRect | null;
  /** The middle of its slot, where its label goes. */
  readonly x: number;
  /** Its label, shortened to fit its slot. */
  readonly label: string;
}

/** Where to draw a velocity chart. */
export interface VelocityGeometry {
  readonly groups: readonly VelocityGroup[];
  /** The height of the average line, if any. */
  readonly average: number | null;
  /** Horizontal lines: zero, the middle and the top. */
  readonly ticks: readonly { readonly y: number; readonly value: number }[];
}

const round = (n: number) => Math.round(n * 100) / 100;
/** About the width of a character of the labels, in SVG units. */
const CHAR_WIDTH = 6.5;

/** `label` shortened with an ellipsis to `max` characters. */
function shorten(label: string, max: number): string {
  if (label.length <= max) return label;
  return max <= 1 ? '…' : `${label.slice(0, max - 1).trimEnd()}…`;
}

/**
 * The geometry of a velocity chart: one slot per sprint, a committed bar
 * and a completed bar side by side in each; the vertical scale goes from
 * zero to the highest value, the average included.
 */
export function velocityGeometry(
  bars: readonly VelocityBar[],
  average: number | null,
  frame: VelocityFrame = VELOCITY_FRAME,
): VelocityGeometry {
  const values = bars.flatMap((b) => [b.committed ?? 0, b.completed ?? 0]);
  const max = Math.max(...values, average ?? 0, 0) || 1;
  const plotWidth = frame.width - frame.left - frame.right;
  const plotHeight = frame.height - frame.top - frame.bottom;
  const base = frame.top + plotHeight;
  const y = (value: number) => round(frame.top + plotHeight * (1 - value / max));
  const slot = bars.length === 0 ? plotWidth : plotWidth / bars.length;
  const barWidth = round(Math.min(slot * 0.3, 40));
  const gap = round(Math.min(slot * 0.05, 4));
  const rect = (x: number, value: number | null): VelocityRect | null =>
    value === null ? null : { x: round(x), y: y(value), width: barWidth, height: round(base - y(value)) };
  const groups = bars.map((bar, i) => {
    const middle = frame.left + slot * i + slot / 2;
    return {
      committed: rect(middle - gap / 2 - barWidth, bar.committed),
      completed: rect(middle + gap / 2, bar.completed),
      x: round(middle),
      label: shorten(bar.label, Math.floor(slot / CHAR_WIDTH)),
    };
  });
  return {
    groups,
    average: average === null ? null : y(average),
    ticks: [0, max / 2, max].map((value) => ({ y: y(value), value: round(value) })),
  };
}

/** The texts a velocity chart shows, in the reader's language. */
export interface VelocityLabels {
  /** What the chart says as a whole, to screen readers. */
  readonly summary: string;
  readonly sprint: string;
  readonly committed: string;
  readonly completed: string;
  readonly average: string;
  /** The caption of the table. */
  readonly caption: string;
}

/**
 * The velocity of a Scrum board (L09-US05): what each of its last closed
 * sprints committed to and completed, side by side, against their average,
 * drawn in SVG with the theme's tokens; or, in `table` view, the same values
 * as a data table. The chart is one image for screen readers, the table
 * their equivalent. Reusable by the board's reports and by dashboard
 * gadgets (L14).
 */
@Component({
  selector: 'ui-velocity-chart',
  templateUrl: './velocity-chart.html',
  styleUrl: './velocity-chart.scss',
})
export class VelocityChart {
  /** The sprints, the oldest first. */
  readonly bars = input.required<readonly VelocityBar[]>();
  /** The average completed; `null` when there is none. */
  readonly average = input<number | null>(null);
  readonly labels = input.required<VelocityLabels>();
  /** A value as the reader reads it (`20 pts`, `7.5 h`). */
  readonly format = input<(value: number) => string>((value) => String(value));
  readonly view = input<'chart' | 'table'>('chart');

  protected readonly frame = VELOCITY_FRAME;
  protected readonly geometry = computed(() => velocityGeometry(this.bars(), this.average()));
}
