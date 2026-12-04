import {
  AfterViewInit,
  Component,
  DestroyRef,
  ElementRef,
  effect,
  inject,
  input,
  viewChild,
} from '@angular/core';

import { GanttEngine } from './gantt-engine';
import { GanttLink, GanttRow } from './gantt-geometry';
import { Day, GanttFormat, GanttScale } from './gantt-time';

/**
 * The timeline of a Gantt (specification §7, L12-US01): its rows' bars,
 * summaries and milestones on a time scale, with their dependencies,
 * drawn on canvases by `GanttEngine` (only what is in view). This wrapper
 * hands it the inputs; the table part, the keyboard layer and the
 * equivalent table view are the screen's (L12-US02, L12-US05).
 */
@Component({
  selector: 'ui-gantt-timeline',
  template: `
    <div #scroller class="scroller" tabindex="0" role="region" [attr.aria-label]="label()">
      <div #spacer class="spacer"></div>
    </div>
    <div #stage class="stage" aria-hidden="true"></div>
  `,
  styleUrl: './gantt.scss',
})
export class GanttTimeline implements AfterViewInit {
  /** The rows, top to bottom. */
  readonly rows = input.required<readonly GanttRow[]>();
  /** The finish-to-start dependencies, by row index. */
  readonly links = input<readonly GanttLink[]>([]);
  readonly scale = input<GanttScale>('week');
  /** Today, in the reader's time zone: its line; none without. */
  readonly today = input<Day | null>(null);
  /** How the header labels read. */
  readonly format = input.required<GanttFormat>();
  /** The timeline's accessible name. */
  readonly label = input.required<string>();

  private readonly scroller = viewChild.required<ElementRef<HTMLElement>>('scroller');
  private readonly spacer = viewChild.required<ElementRef<HTMLElement>>('spacer');
  private readonly stage = viewChild.required<ElementRef<HTMLElement>>('stage');
  private readonly destroyRef = inject(DestroyRef);
  private current: GanttEngine | null = null;

  /** The engine, once the view is ready. */
  get engine(): GanttEngine | null {
    return this.current;
  }

  constructor() {
    effect(() => {
      const rows = this.rows();
      const links = this.links();
      const today = this.today();
      this.current?.setData(rows, links, today);
    });
    effect(() => {
      const scale = this.scale();
      this.current?.setScale(scale);
    });
    effect(() => {
      const format = this.format();
      this.current?.setFormat(format);
    });
  }

  ngAfterViewInit(): void {
    const engine = new GanttEngine({
      scroller: this.scroller().nativeElement,
      spacer: this.spacer().nativeElement,
      stage: this.stage().nativeElement,
    });
    engine.setFormat(this.format());
    engine.setScale(this.scale());
    engine.setData(this.rows(), this.links(), this.today());
    this.current = engine;
    this.destroyRef.onDestroy(() => engine.destroy());
  }
}
