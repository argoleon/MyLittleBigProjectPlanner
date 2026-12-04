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
import { MatDialog } from '@angular/material/dialog';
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
  GanttDrag,
  GanttLink,
  GanttScale,
  GanttTimeline,
  LocalDatePipe,
  LocalNumberPipe,
  LocaleService,
  createIssueLink,
  dayOf,
  ganttFormat,
  ganttOfQuery,
  isApiProblem,
  rescheduleIssue,
  todayIn,
} from 'ui';
import { firstValueFrom } from 'rxjs';

import { DependencyLagDialog, DependencyLagDialogData, lagText } from '../issues/dependency-lag-dialog';
import { QueryEditor } from '../search/query-editor';
import { QueryErrorMessage, queryErrorMessage } from '../search/query-error';
import {
  GanttLine,
  NewDates,
  datesOf,
  ganttChart,
  lastQuery,
  openingDay,
  rememberQuery,
  scaleOf,
  withTicket,
} from './gantt-lines';
import { RescheduleChoice, RescheduleDialog, RescheduleDialogData } from './reschedule-dialog';

/** Lines drawn above and below those in view, so that scrolling shows no gap. */
const OVERSCAN = 8;
/** The violated dependencies listed above the chart, at most. */
const VIOLATIONS_LISTED = 50;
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
 *
 * Members who may edit a project's tickets move their bars and resize
 * them (L12-US03). A ticket moved with assignments asks first whether
 * they follow (`RescheduleDialog`); the save is one request, with the
 * version read: refused, the bar goes back and the reason shows; a ticket
 * changed meanwhile is loaded again.
 *
 * They also draw a dependency from a bar's handle onto another
 * (L12-US04): its lag asked in `DependencyLagDialog`, it is saved as a
 * "blocks" link. Dependencies not met show in their color and are listed
 * above the chart; the chart is read again after each change, in place.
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
  private readonly dialog = inject(MatDialog);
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
  /** Charts loaded so far: a save, or the chart read again after one, does not count as one. */
  private loads = 0;
  /** The next load reads the chart again in place: same scroll, same days. */
  private inPlace = false;

  protected readonly gantt = resource({
    params: () => (this.ran() ? { query: this.ran(), run: this.runs() } : undefined),
    loader: async ({ params }) => {
      const inPlace = this.inPlace;
      this.inPlace = false;
      const gantt = await this.api.invoke(ganttOfQuery, { body: { query: params.query } });
      rememberQuery(params.query);
      return { gantt, load: inPlace ? this.loads : ++this.loads };
    },
  });
  /** The Gantt shown. */
  protected readonly data = computed(() => (this.gantt.hasValue() ? this.gantt.value().gantt : null));
  /** Which load it comes from: a new one goes back to the top and to its opening day. */
  private readonly load = computed(() => (this.gantt.hasValue() ? this.gantt.value().load : 0));
  protected readonly chart = computed(() => {
    const data = this.data();
    return data ? ganttChart(data) : null;
  });
  protected readonly lines = computed(() => this.chart()?.lines ?? []);
  /** The dependencies not met: all counted, the first listed. */
  protected readonly violations = computed(() => this.chart()?.violations ?? []);
  protected readonly listedViolations = computed(() => this.violations().slice(0, VIOLATIONS_LISTED));
  protected readonly lagText = lagText;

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
    // A new chart: back to the top, both parts; a ticket saved keeps the place.
    effect(() => {
      this.load();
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
      this.load();
      const chart = untracked(() => this.chart());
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

  /** Reads the chart again in place, its value kept meanwhile: a change may have broken or met dependencies. */
  private refresh(): void {
    this.inPlace = true;
    this.gantt.reload();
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

  /** The last reschedule: saved, or why not. */
  protected readonly notice = signal<{ readonly error: boolean; readonly text: string } | null>(null);
  /** A save in progress: no other drop meanwhile. */
  protected readonly saving = signal(false);

  /**
   * A bar dropped at other dates: asks how the assignments follow when it
   * has some and was moved, then saves; cancelled or refused, it goes back.
   */
  protected async reschedule(drag: GanttDrag): Promise<void> {
    const line = this.lines()[drag.row];
    if (!line || line.kind === 'group' || this.saving()) {
      this.timeline()?.clearDrag();
      return;
    }
    const from: NewDates = { startDate: line.start, dueDate: line.end };
    const to = datesOf(line, drag);
    let choice: RescheduleChoice = { shift: 'none', force: false };
    if (drag.mode === 'move' && line.assignmentCount > 0) {
      const data: RescheduleDialogData = {
        id: line.id,
        key: line.key,
        from,
        to,
        assignmentCount: line.assignmentCount,
      };
      const chosen = await firstValueFrom(
        this.dialog
          .open<RescheduleDialog, RescheduleDialogData, RescheduleChoice>(RescheduleDialog, { data })
          .afterClosed(),
      );
      if (!chosen) {
        this.timeline()?.clearDrag();
        return;
      }
      choice = chosen;
    }
    this.saving.set(true);
    this.notice.set(null);
    const ticket = line.key;
    try {
      const saved = await this.api.invoke(rescheduleIssue, {
        idOrKey: line.id,
        'If-Match': `"${line.version}"`,
        body: { ...to, shift: choice.shift, force: choice.force },
      });
      const dates: NewDates = { startDate: saved.startDate, dueDate: saved.dueDate };
      this.gantt.update((value) =>
        value ? { ...value, gantt: withTicket(value.gantt, line.id, dates, saved.version) } : value,
      );
      const saidKey = choice.shift === 'none' ? 'gantt.reschedule.saved' : 'gantt.reschedule.savedWithAssignments';
      this.notice.set({ error: false, text: this.transloco.translate(saidKey, { ticket }) });
      // Its dependencies may be met, or not, now.
      if (this.chart()?.links.some((link) => link.from === drag.row || link.to === drag.row)) this.refresh();
    } catch (error) {
      this.timeline()?.clearDrag();
      const reason = this.transloco.translate(isApiProblem(error) ? error.translationKey : 'errors.unknown');
      this.notice.set({ error: true, text: this.transloco.translate('gantt.reschedule.refused', { ticket, reason }) });
      // Changed meanwhile: the chart as it is now.
      if (isApiProblem(error) && error.status === 412) this.retry();
    } finally {
      this.saving.set(false);
    }
  }

  /**
   * A dependency drawn from one ticket onto another: its lag asked, then
   * saved as "the first blocks the second"; the chart read again.
   */
  protected async link(drawn: GanttLink): Promise<void> {
    const lines = this.lines();
    const predecessor = lines[drawn.from];
    const successor = lines[drawn.to];
    if (!predecessor || !successor || predecessor.kind === 'group' || successor.kind === 'group' || this.saving()) return;
    const data: DependencyLagDialogData = {
      mode: 'new',
      predecessor: { key: predecessor.key, summary: predecessor.title },
      successor: { key: successor.key, summary: successor.title },
      lag: 0,
      save: async (lagDays) => {
        await this.api.invoke(createIssueLink, {
          idOrKey: predecessor.id,
          body: { relation: 'blocks', issue: successor.id, lagDays },
        });
      },
    };
    this.saving.set(true);
    this.notice.set(null);
    try {
      const lag = await firstValueFrom(
        this.dialog
          .open<DependencyLagDialog, DependencyLagDialogData, number>(DependencyLagDialog, { data, width: 'min(480px, 100vw)' })
          .afterClosed(),
      );
      // Cancelled (closed without a lag): nothing saved.
      if (typeof lag !== 'number') return;
      const params = { predecessor: predecessor.key, successor: successor.key };
      this.notice.set({ error: false, text: this.transloco.translate('gantt.dependencies.saved', params) });
      this.refresh();
    } finally {
      this.saving.set(false);
    }
  }
}
