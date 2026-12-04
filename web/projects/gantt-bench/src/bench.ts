import { AfterViewInit, Component, viewChild } from '@angular/core';
import { GANTT_SCALES, GanttEngine, GanttFrame, GanttScale, GanttTimeline, ganttFormat } from 'ui';
import { syntheticGantt } from 'ui/testing';

/** What the benchmark reads from the page (web/bench/gantt.bench.ts). */
export interface GanttBenchProbe {
  /** Every frame drawn, in order. */
  readonly frames: GanttFrame[];
  /** When the first frame was drawn, in milliseconds since the navigation. */
  firstFrameAt: number | null;
  readonly rows: number;
  readonly links: number;
  /** The day the timeline opens on. */
  readonly today: number;
  readonly engine: GanttEngine;
}

declare global {
  interface Window {
    ganttBench?: GanttBenchProbe;
  }
}

/** A number of the address' query, or `fallback`. */
function param(params: URLSearchParams, name: string, fallback: number): number {
  const value = Number(params.get(name));
  return Number.isInteger(value) && value > 0 ? value : fallback;
}

/**
 * The Gantt benchmark's page (L12-US01): the timeline over the whole
 * window with synthetic data (`?rows=5000&links=2000&scale=week`, and
 * `&theme=dark`), its frames exposed to the benchmark as
 * `window.ganttBench`. Never shipped: `just gantt-bench` serves it.
 */
@Component({
  selector: 'bench-root',
  imports: [GanttTimeline],
  template: `
    <main class="timeline">
      <ui-gantt-timeline
        class="timeline"
        [rows]="data.rows"
        [links]="data.links"
        [today]="data.today"
        [scale]="scale"
        [format]="format"
        label="Gantt benchmark"
      />
    </main>
  `,
  styleUrl: './bench.scss',
})
export class Bench implements AfterViewInit {
  private readonly params = new URLSearchParams(location.search);
  protected readonly data = syntheticGantt({
    rows: param(this.params, 'rows', 5_000),
    links: param(this.params, 'links', 2_000),
  });
  protected readonly scale: GanttScale =
    GANTT_SCALES.find((scale) => scale === this.params.get('scale')) ?? 'week';
  protected readonly format = ganttFormat('en', {
    week: (week) => `W${week}`,
    quarter: (quarter) => `Q${quarter}`,
  });
  private readonly timeline = viewChild.required(GanttTimeline);

  constructor() {
    if (this.params.get('theme') === 'dark') document.documentElement.dataset['theme'] = 'dark';
  }

  ngAfterViewInit(): void {
    const engine = this.timeline().engine;
    if (!engine) return;
    const probe: GanttBenchProbe = {
      frames: [],
      firstFrameAt: null,
      rows: this.data.rows.length,
      links: this.data.links.length,
      today: this.data.today,
      engine,
    };
    engine.onFrame = (frame) => {
      probe.firstFrameAt ??= performance.now();
      probe.frames.push(frame);
    };
    engine.scrollToDay(this.data.today);
    window.ganttBench = probe;
  }
}
