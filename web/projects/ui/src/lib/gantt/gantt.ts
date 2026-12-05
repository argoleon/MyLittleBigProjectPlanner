import {
  AfterViewInit,
  Component,
  DestroyRef,
  ElementRef,
  effect,
  inject,
  input,
  output,
  viewChild,
} from '@angular/core';

import { GanttDrag } from './gantt-drag';
import { GanttEngine } from './gantt-engine';
import { GanttLink, GanttRow } from './gantt-geometry';
import { Day, GanttFormat, GanttScale } from './gantt-time';

/**
 * The timeline of a Gantt (specification §7, L12-US01): its rows' bars,
 * summaries and milestones on a time scale, with their dependencies,
 * drawn on canvases by `GanttEngine` (only what is in view). This wrapper
 * hands it the inputs; the table part, the keyboard layer and the
 * equivalent table view are the screen's (L12-US02, L12-US05): the table
 * part follows `scrolled` and leads with `scrollTo`. Editable rows are
 * dragged and resized (L12-US03): a drop comes out as `rescheduled`, its
 * ghost shown until new rows come in or `clearDrag()` puts the bar back.
 * A dependency drawn from the handle past an editable row's end onto
 * another comes out as `linked` (L12-US04). The screen's keyboard layer
 * outlines its row with `focusRow`, shows a move with `preview` and brings
 * a row into view with `revealRow` (L12-US05).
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
  /** The row focused in the screen's keyboard layer, outlined (L12-US05). */
  readonly focusRow = input<number | null>(null);
  /** The rows scrolled vertically: the offset of the first row shown, in pixels. */
  readonly scrolled = output<number>();
  /** An editable bar dropped at other dates: the screen saves them, or puts it back. */
  readonly rescheduled = output<GanttDrag>();
  /** A dependency drawn from an editable row onto another (L12-US04): the screen saves it. */
  readonly linked = output<GanttLink>();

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
    effect(() => {
      const focused = this.focusRow();
      this.current?.setFocus(focused);
    });
  }

  /** Shows a move made with the keyboard as a ghost (none: puts the bar back). */
  preview(drag: GanttDrag | null): void {
    this.current?.preview(drag);
  }

  /** Brings the shape of row `index` into view sideways. */
  revealRow(index: number): void {
    this.current?.revealRow(index);
  }

  /** Scrolls the rows to `top` pixels, as the table part beside them does. */
  scrollTo(top: number): void {
    const scroller = this.scroller().nativeElement;
    if (scroller.scrollTop !== top) scroller.scrollTop = top;
  }

  /** Scrolls so that `day` shows a third into the view. */
  scrollToDay(day: Day): void {
    this.current?.scrollToDay(day);
  }

  /** Puts a dropped bar back where its row says. */
  clearDrag(): void {
    this.current?.clearDrag();
  }

  /** Whether a gesture is in progress (a drag, a drop or a preview not yet saved, a dependency drawn). */
  busy(): boolean {
    return this.current?.busy ?? false;
  }

  /**
   * How much higher the rows' area is beside the timeline than in it: its
   * horizontal scrollbar, which the table part leaves at its bottom to
   * scroll as far.
   */
  scrollbarHeight(): number {
    const scroller = this.scroller().nativeElement;
    return Math.max(0, scroller.offsetHeight - scroller.clientHeight);
  }

  ngAfterViewInit(): void {
    const scroller = this.scroller().nativeElement;
    const scrolled = () => this.scrolled.emit(scroller.scrollTop);
    scroller.addEventListener('scroll', scrolled, { passive: true });
    this.destroyRef.onDestroy(() => scroller.removeEventListener('scroll', scrolled));
    const engine = new GanttEngine({
      scroller: this.scroller().nativeElement,
      spacer: this.spacer().nativeElement,
      stage: this.stage().nativeElement,
    });
    engine.setFormat(this.format());
    engine.setScale(this.scale());
    engine.setData(this.rows(), this.links(), this.today());
    engine.setFocus(this.focusRow());
    engine.onReschedule = (drag) => this.rescheduled.emit(drag);
    engine.onLink = (link) => this.linked.emit(link);
    this.current = engine;
    this.destroyRef.onDestroy(() => engine.destroy());
  }
}
