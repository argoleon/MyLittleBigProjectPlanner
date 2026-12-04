import {
  Component,
  ElementRef,
  afterNextRender,
  afterRenderEffect,
  computed,
  effect,
  inject,
  input,
  resource,
  signal,
  untracked,
  viewChild,
} from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatButtonToggleModule } from '@angular/material/button-toggle';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { Router, RouterLink } from '@angular/router';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import {
  Api,
  Avatar,
  EmptyState,
  ErrorState,
  GANTT_SCALES,
  GanttScale,
  GanttTimeline,
  LocalDatePipe,
  LocalNumberPipe,
  LocaleService,
  dayOf,
  ganttFormat,
  ganttOfQuery,
  isApiProblem,
  todayIn,
} from 'ui';

import { QueryEditor } from '../search/query-editor';
import { QueryErrorMessage, queryErrorMessage } from '../search/query-error';
import { GanttLine, ganttChart, lastQuery, openingDay, rememberQuery, scaleOf } from './gantt-lines';

/** Lines drawn above and below those in view, so that scrolling shows no gap. */
const OVERSCAN = 8;
/** The row height when the theme's token cannot be read. */
const DEFAULT_ROW_HEIGHT = 36;

/**
 * The multi-project Gantt (mockup 02, specification §7, L12-US02): the
 * tickets of a query, grouped by project under each project's summary,
 * with milestones and finish-to-start dependencies, at the scale chosen.
 * The query and the scale are in the address (`?q=`, `?scale=`); without
 * a query, the last one run in this browser.
 *
 * Two parts scroll together: the table (key, title, dates, assignee), of
 * which only the lines in view are in the page, and the timeline drawn by
 * `ui-gantt-timeline`.
 */
@Component({
  selector: 'app-gantt-page',
  imports: [
    Avatar,
    EmptyState,
    ErrorState,
    GanttTimeline,
    LocalDatePipe,
    LocalNumberPipe,
    MatButtonModule,
    MatButtonToggleModule,
    MatIconModule,
    MatProgressBarModule,
    QueryEditor,
    RouterLink,
    TranslocoPipe,
  ],
  templateUrl: './gantt-page.html',
  styleUrl: './gantt-page.scss',
})
export class GanttPage {
  /** The query of the address (`?q=`). */
  readonly q = input<string>();
  /** The scale of the address (`?scale=`). */
  readonly scale = input<string>();

  private readonly api = inject(Api);
  private readonly router = inject(Router);
  private readonly transloco = inject(TranslocoService);
  private readonly locale = inject(LocaleService);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  private readonly editor = viewChild(QueryEditor);
  private readonly timeline = viewChild(GanttTimeline);
  private readonly body = viewChild<ElementRef<HTMLElement>>('body');

  protected readonly scales = GANTT_SCALES;
  /** The query being written. */
  protected readonly draft = signal('');
  /** The query run: the address's. */
  protected readonly ran = computed(() => (this.q() ?? '').trim());
  protected readonly currentScale = computed<GanttScale>(() => scaleOf(this.scale()));
  /** Bumped to run the same query again. */
  private readonly runs = signal(0);

  protected readonly gantt = resource({
    params: () => (this.ran() ? { query: this.ran(), run: this.runs() } : undefined),
    loader: async ({ params }) => {
      const gantt = await this.api.invoke(ganttOfQuery, { body: { query: params.query } });
      rememberQuery(params.query);
      return gantt;
    },
  });
  protected readonly chart = computed(() => (this.gantt.hasValue() ? ganttChart(this.gantt.value()) : null));
  protected readonly lines = computed(() => this.chart()?.lines ?? []);

  /** Why the query was refused, when the API says so. */
  protected readonly queryError = computed<QueryErrorMessage | null>(() => {
    const error = this.gantt.error();
    if (!isApiProblem(error) || error.code !== 'query.invalid' || !error.query) return null;
    return queryErrorMessage(error.query, (key, params) => this.transloco.translate(key, params));
  });
  /** Another failure than a refused query. */
  protected readonly loadError = computed(() => (this.queryError() ? null : this.gantt.error()));

  /** Today, in the member's time zone. */
  protected readonly todayIso = computed(() => todayIn(this.locale.timeZone()));
  protected readonly today = computed(() => dayOf(this.todayIso()));
  /** How the timeline's header reads, in the member's language. */
  protected readonly format = computed(() => {
    this.locale.language();
    return ganttFormat(this.locale.formattingLocale(), {
      week: (week) => this.transloco.translate('gantt.weekLabel', { week }),
      quarter: (quarter) => this.transloco.translate('gantt.quarterLabel', { quarter }),
    });
  });

  /** The table part: how far it is scrolled, how high, the height of a line. */
  protected readonly top = signal(0);
  private readonly height = signal(0);
  protected readonly rowHeight = signal(DEFAULT_ROW_HEIGHT);
  /** Room left under the table's lines for the timeline's horizontal scrollbar. */
  protected readonly bottomGap = signal(0);
  /** The lines in the page: those in view, and a few around. */
  protected readonly shown = computed(() => {
    const lines = this.lines();
    const rowHeight = this.rowHeight();
    const first = Math.max(0, Math.floor(this.top() / rowHeight) - OVERSCAN);
    const last = Math.min(lines.length, Math.ceil((this.top() + this.height()) / rowHeight) + OVERSCAN);
    return lines.slice(first, last).map((line, i) => ({ line, index: first + i }));
  });

  constructor() {
    // The address's query goes in the field; without one, the last one run here.
    effect(() => {
      const query = this.ran();
      untracked(() => {
        this.draft.set(query);
        if (!query && this.q() === undefined) {
          const last = lastQuery();
          if (last) void this.router.navigate([], { queryParams: { q: last }, queryParamsHandling: 'merge', replaceUrl: true });
        }
      });
    });
    // A refused query: the editor, the part concerned selected.
    effect(() => {
      const error = this.queryError();
      if (!error) return;
      this.editor()?.focusRange(error.start, Math.max(error.start, error.end));
    });
    // New lines: back to the top, both parts.
    effect(() => {
      this.lines();
      untracked(() => this.scrolled(0));
    });
    // The table part's height follows the window; the room for the timeline's scrollbar too.
    effect((onCleanup) => {
      const body = this.body()?.nativeElement;
      if (!body) return;
      const measure = () => {
        this.height.set(body.clientHeight);
        this.rowHeight.set(this.readRowHeight());
        this.bottomGap.set(this.timeline()?.scrollbarHeight() ?? 0);
      };
      measure();
      if (typeof ResizeObserver === 'undefined') return;
      const observer = new ResizeObserver(measure);
      observer.observe(body);
      onCleanup(() => observer.disconnect());
    });
    afterNextRender(() => this.rowHeight.set(this.readRowHeight()));
    // A new chart, once drawn: today when its tickets span it, else their first day.
    afterRenderEffect(() => {
      const chart = this.chart();
      const timeline = this.timeline();
      if (!chart || !timeline) return;
      const day = openingDay(chart.rows, untracked(() => this.today()));
      if (day !== null) timeline.scrollToDay(day);
    });
  }

  private readRowHeight(): number {
    const raw = getComputedStyle(this.host.nativeElement).getPropertyValue('--app-gantt-row-height');
    const value = parseFloat(raw);
    return Number.isFinite(value) && value > 0 ? value : DEFAULT_ROW_HEIGHT;
  }

  /** Runs the query written: in the address, so the history keeps it. */
  protected run(): void {
    const query = this.draft().trim();
    if (query === this.ran()) {
      this.retry();
      return;
    }
    void this.router.navigate([], { queryParams: { q: query || null }, queryParamsHandling: 'merge' });
  }

  protected retry(): void {
    this.runs.update((n) => n + 1);
  }

  protected setScale(scale: GanttScale): void {
    void this.router.navigate([], {
      queryParams: { scale: scale === 'week' ? null : scale },
      queryParamsHandling: 'merge',
      replaceUrl: true,
    });
  }

  /** Shows today in the timeline. */
  protected showToday(): void {
    this.timeline()?.scrollToDay(this.today());
  }

  /** One part scrolled vertically: the other follows. */
  protected scrolled(top: number): void {
    this.top.set(top);
    // The timeline's scrollbar shows once its rows are laid out: measured where it matters.
    this.bottomGap.set(this.timeline()?.scrollbarHeight() ?? 0);
    const body = this.body()?.nativeElement;
    if (body && body.scrollTop !== top) body.scrollTop = top;
    this.timeline()?.scrollTo(top);
  }

  protected bodyScrolled(event: Event): void {
    this.scrolled((event.target as HTMLElement).scrollTop);
  }

  protected excerpt(error: QueryErrorMessage): [string, string, string] {
    const query = this.ran();
    return [query.slice(0, error.start), query.slice(error.start, error.end) || ' ', query.slice(error.end)];
  }

  protected readonly trackLine = (line: GanttLine) => line.id;
}
