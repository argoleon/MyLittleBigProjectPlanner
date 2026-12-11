import {
  Component,
  DestroyRef,
  ElementRef,
  Injector,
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
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { MatButtonModule } from '@angular/material/button';
import { MatButtonToggleModule } from '@angular/material/button-toggle';
import { MatDialog } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { Router, RouterLink } from '@angular/router';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import {
  Api,
  AuthService,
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
  Realtime,
  RealtimeEvent,
  createIssueLink,
  dayOf,
  formatLocalDate,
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
import { GanttDependenciesDialog, GanttDependenciesDialogData, GanttTicketRef } from './dependencies-dialog';
import { ganttKeyAction, keyDrag, targetRow } from './gantt-keys';
import {
  GanttLine,
  NewDates,
  concernsGantt,
  datesOf,
  dependenciesOf,
  ganttChart,
  lastQuery,
  openingDay,
  rememberQuery,
  scaleOf,
  withTicket,
} from './gantt-lines';
import { GanttDateChange, GanttTable } from './gantt-table';
import { RescheduleChoice, RescheduleDialog, RescheduleDialogData } from './reschedule-dialog';
import { GanttShortcutsDialog } from './shortcuts-dialog';

/** Lines drawn above and below those in view, so that scrolling shows no gap. */
const OVERSCAN = 8;
/** The violated dependencies listed above the chart, at most. */
const VIOLATIONS_LISTED = 50;
/** The row height when the theme's token cannot be read. */
const DEFAULT_ROW_HEIGHT = 36;
/** How long the page waits for a burst of changes made elsewhere to end before reading again (L12-US06). */
export const LIVE_DELAY_MS = 1_000;
/** The polite status about other members' changes, at most this often. */
export const LIVE_SAID_MS = 10_000;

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
 *
 * Without a mouse (L12-US05): the table part is a grid whose rows take the
 * focus in turn (one tabbable), outlined on the timeline and announced with
 * their key, title, dates, assignee and dependencies. The keys (`gantt-keys`)
 * move between rows, preview a move or an end date changed (Enter saves
 * through the same flow as a drop, Escape puts it back) and open the
 * ticket's dependencies (`GanttDependenciesDialog`); `?` lists them. The
 * same rows show as a table (`?view=table`, `GanttTable`) whose dates are
 * changed in place.
 *
 * Live (L12-US06): a real-time signal about one of its tickets or projects
 * reads the chart again in place once the burst has ended
 * (`LIVE_DELAY_MS`), after any gesture in progress; other members' changes
 * are said politely, at most every `LIVE_SAID_MS`. A save racing a change
 * made elsewhere is refused by its version, and says so.
 */
@Component({
  selector: 'app-gantt-page',
  imports: [
    Avatar,
    EmptyState,
    ErrorState,
    GanttTable,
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
  /** The view of the address (`?view=table`), the chart by default. */
  readonly view = input<string>();

  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);
  private readonly router = inject(Router);
  private readonly transloco = inject(TranslocoService);
  private readonly locale = inject(LocaleService);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  private readonly auth = inject(AuthService);
  /** A re-read for changes made elsewhere, waiting for their burst to end. */
  private liveTimer: ReturnType<typeof setTimeout> | null = null;
  /** Other members changed something since the last re-read: said once read again. */
  private liveByOthers = false;
  private liveSaidAt = 0;
  private readonly injector = inject(Injector);
  /** Left meanwhile (a dialog closed by the navigation): nothing to focus. */
  private destroyed = false;
  private readonly editor = viewChild(QueryEditor);
  private readonly timeline = viewChild(GanttTimeline);
  private readonly body = viewChild<ElementRef<HTMLElement>>('body');

  protected readonly scales = GANTT_SCALES;
  /** The query being written. */
  protected readonly draft = signal('');
  /** The query run: the address's. */
  protected readonly ran = computed(() => (this.q() ?? '').trim());
  protected readonly currentScale = computed<GanttScale>(() => scaleOf(this.scale()));
  protected readonly tableView = computed(() => this.view() === 'table');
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
    const shown = lines.slice(first, last).map((line, i) => ({ line, index: first + i }));
    // The focused row stays in the page, scrolled away or not: Tab reaches the grid through it.
    const focus = this.focusIndex();
    if (focus < lines.length && (focus < first || focus >= last)) shown.push({ line: lines[focus], index: focus });
    return shown;
  });

  /** The row of the grid that takes the focus (L12-US05). */
  protected readonly focusIndex = signal(0);
  /** The line of the focused row: read again, the chart may put it elsewhere. */
  private focusedId: string | null = null;
  /** A move previewed with the keys: its row, what moves and by how many steps. */
  private readonly keyMove = signal<{ readonly index: number; readonly mode: 'move' | 'end'; readonly steps: number } | null>(null);
  /** What the live region says: a move previewed, saved or put back. */
  protected readonly announcement = signal('');

  constructor() {
    inject(DestroyRef).onDestroy(() => {
      this.destroyed = true;
      if (this.liveTimer) clearTimeout(this.liveTimer);
    });
    // Changes made elsewhere (L12-US06): the chart read again in place.
    inject(Realtime)
      .events.pipe(takeUntilDestroyed())
      .subscribe((event) => this.onRealtime(event));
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
    // A new chart: back to the top, both parts, the first row focusable; a ticket saved keeps the place.
    effect(() => {
      this.load();
      untracked(() => {
        this.focusIndex.set(0);
        this.focusedId = null;
        this.keyMove.set(null);
        this.scrolled(0);
      });
    });
    // Read again in place (a save, a dependency), the projects may come in another order: the focus follows its line.
    effect(() => {
      const lines = this.lines();
      untracked(() => {
        const id = this.focusedId;
        if (id === null || lines[this.focusIndex()]?.id === id) return;
        const moved = lines.findIndex((line) => line.id === id);
        if (moved < 0) return;
        if (this.body()?.nativeElement.contains(document.activeElement)) this.focusRow(moved);
        else this.focused(moved);
      });
    });
    // Back from the table view: the rows' part starts at the top again.
    effect(() => {
      this.tableView();
      untracked(() => this.top.set(0));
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
    // Changes made elsewhere waiting to be read: read now.
    if (this.liveTimer) clearTimeout(this.liveTimer);
    this.liveTimer = null;
    this.inPlace = true;
    this.gantt.reload();
  }

  /**
   * A real-time signal: about one of the chart's tickets or projects (or
   * everything to read again), the chart is read again once the burst of
   * changes has ended. The member's own changes come back too: read again
   * (another tab), but not said.
   */
  private onRealtime(event: RealtimeEvent): void {
    if (event.type === 'notifications' || event.type === 'dashboard') return;
    const gantt = this.data();
    if (!gantt) return;
    if (event.type === 'issue') {
      if (!concernsGantt(gantt, event.signal)) return;
      if (event.signal.actorId !== this.auth.session()?.account.id) this.liveByOthers = true;
    }
    this.liveSoon();
  }

  private liveSoon(): void {
    if (this.liveTimer) clearTimeout(this.liveTimer);
    this.liveTimer = setTimeout(() => {
      this.liveTimer = null;
      this.applyLive();
    }, LIVE_DELAY_MS);
  }

  /** Reads the chart again for the changes made elsewhere, once no gesture of the member's is in progress. */
  private applyLive(): void {
    if (this.destroyed) return;
    if (this.busy()) {
      this.liveSoon();
      return;
    }
    this.refresh();
    if (this.liveByOthers && Date.now() - this.liveSaidAt >= LIVE_SAID_MS) {
      this.liveSaidAt = Date.now();
      this.announcement.set(this.transloco.translate('gantt.live.updated'));
    }
    this.liveByOthers = false;
  }

  /**
   * A gesture of the member's that new data would interrupt: a bar dragged,
   * dropped or previewed not yet saved, a dependency drawn, a dialog open,
   * a save or a load under way, a date being typed in the table view. Its
   * save carries the version read: a ticket changed meanwhile is refused.
   */
  private busy(): boolean {
    return (
      this.saving() ||
      this.gantt.isLoading() ||
      this.keyMove() !== null ||
      this.dialog.openDialogs.length > 0 ||
      (this.timeline()?.busy() ?? false) ||
      this.host.nativeElement.querySelector('app-gantt-table .date-input:focus') !== null
    );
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

  /** Shows the chart or the table view; in the address. */
  protected setView(view: 'chart' | 'table'): void {
    this.cancelMove(false);
    void this.router.navigate([], {
      queryParams: { view: view === 'table' ? 'table' : null },
      queryParamsHandling: 'merge',
      replaceUrl: true,
    });
  }

  protected showShortcuts(): void {
    this.dialog.open(GanttShortcutsDialog, { width: 'min(560px, 100vw)' });
  }

  /** A planning date as read aloud: "Nov 9". */
  private say(date: string): string {
    return formatLocalDate(date, this.locale.formattingLocale(), { day: 'numeric', month: 'short' });
  }

  /** The dates of a line, as read aloud. */
  private datesText(start: string | null, end: string | null): string {
    if (start && end && start !== end) return this.transloco.translate('gantt.keyboard.dates', { start: this.say(start), end: this.say(end) });
    const on = start ?? end;
    return on ? this.transloco.translate('gantt.keyboard.onDay', { date: this.say(on) }) : this.transloco.translate('gantt.keyboard.noDates');
  }

  /** What the row `index` says when focused: its key, title, dates, assignee and dependencies. */
  protected rowLabel(index: number): string {
    const chart = this.chart();
    const line = chart?.lines[index];
    if (!chart || !line) return '';
    const t = (key: string, params?: Record<string, unknown>) => this.transloco.translate(key, params);
    const parts = [line.key];
    if (line.kind === 'group') {
      parts.push(t('gantt.keyboard.project', { name: line.title }), this.datesText(line.start, line.end));
      return parts.join(', ');
    }
    parts.push(line.kind === 'milestone' ? `${t('gantt.milestone')} ${line.title}` : line.title, this.datesText(line.start, line.end));
    parts.push(line.assignee ? t('gantt.keyboard.assignee', { name: line.assignee.name }) : t('gantt.keyboard.unassigned'));
    const { predecessors, successors } = dependenciesOf(chart, index);
    if (predecessors.length > 0) parts.push(t('gantt.keyboard.waitsFor', { keys: predecessors.map((d) => chart.lines[d.from].key).join(', ') }));
    if (successors.length > 0) parts.push(t('gantt.keyboard.waitedFor', { keys: successors.map((d) => chart.lines[d.to].key).join(', ') }));
    if (predecessors.some((d) => d.violated)) parts.push(t('gantt.keyboard.notMet'));
    return parts.join(', ');
  }

  /** A row took the focus (keys or click): a move previewed elsewhere is put back. */
  protected focused(index: number): void {
    if (this.keyMove() && this.keyMove()!.index !== index) this.cancelMove(true);
    this.focusIndex.set(index);
    this.focusedId = this.lines()[index]?.id ?? null;
  }

  /** A key in the grid (`ganttKeyAction`). */
  protected onKey(event: KeyboardEvent): void {
    const action = ganttKeyAction(event);
    if (!action) return;
    event.preventDefault();
    const index = this.focusIndex();
    switch (action.kind) {
      case 'row': {
        const page = Math.max(1, Math.floor(this.height() / this.rowHeight()));
        this.focusRow(targetRow(index, action.to, this.lines().length, page));
        return;
      }
      case 'shift':
        this.shift(index, action.mode, action.steps);
        return;
      case 'enter':
        void this.enter(index);
        return;
      case 'cancel':
        this.cancelMove(true);
        return;
      case 'dependencies':
        void this.openDependencies(index);
        return;
      case 'help':
        this.showShortcuts();
        return;
    }
  }

  /** Focuses the row `index`: scrolled into view in both parts, then focused once in the page. */
  private focusRow(index: number): void {
    this.focused(index);
    const rowHeight = this.rowHeight();
    const y = index * rowHeight;
    const top = this.top();
    const height = this.height();
    if (y < top) this.scrolled(y);
    else if (y + rowHeight > top + height) this.scrolled(Math.max(0, y + rowHeight - height));
    this.timeline()?.revealRow(index);
    afterNextRender(
      () => {
        const row = this.body()?.nativeElement.querySelector<HTMLElement>(`[data-index="${index}"]`);
        row?.focus({ preventScroll: true });
      },
      { injector: this.injector },
    );
  }

  /** Moves the ticket of row `index`, or its end date, by `steps` more steps: a preview. */
  private shift(index: number, mode: 'move' | 'end', steps: number): void {
    const line = this.lines()[index];
    const row = this.chart()?.rows[index];
    if (!line || !row) return;
    if (line.kind === 'group' || !line.editable || this.saving()) {
      this.announcement.set(this.transloco.translate('gantt.keyboard.readOnly', { key: line.key }));
      return;
    }
    if (line.start === null && line.end === null) {
      this.announcement.set(this.transloco.translate('gantt.keyboard.undated', { key: line.key }));
      return;
    }
    const current = this.keyMove();
    const total = (current && current.index === index && current.mode === mode ? current.steps : 0) + steps;
    const drag = keyDrag(row, index, mode, total, this.currentScale());
    this.keyMove.set({ index, mode, steps: total });
    this.timeline()?.revealRow(index);
    this.timeline()?.preview(drag);
    const dates = drag ? datesOf(line, drag) : { startDate: line.start, dueDate: line.end };
    this.announcement.set(
      this.transloco.translate('gantt.keyboard.preview', { key: line.key, dates: this.datesText(dates.startDate, dates.dueDate) }),
    );
  }

  /** Enter: saves the move previewed, as a drop would; without one, opens the row's ticket or project. */
  private async enter(index: number): Promise<void> {
    const move = this.keyMove();
    const line = this.lines()[index];
    const row = this.chart()?.rows[index];
    if (move && move.index === index && line && row) {
      const drag = keyDrag(row, index, move.mode, move.steps, this.currentScale());
      this.keyMove.set(null);
      if (!drag) {
        this.cancelMove(true);
        return;
      }
      this.notice.set(null);
      await this.reschedule(drag);
      // Saved or refused: the notice (a status) says so; nothing said: the assignments' question was cancelled.
      this.announcement.set(this.notice() ? '' : this.transloco.translate('gantt.keyboard.cancelled', { key: line.key }));
      return;
    }
    if (!line) return;
    await this.router.navigate(line.kind === 'group' ? ['/nodes', line.id] : ['/issues', line.key]);
  }

  /** Puts back a move previewed with the keys; says so when `say`. */
  private cancelMove(say: boolean): void {
    const move = this.keyMove();
    if (!move) return;
    this.keyMove.set(null);
    this.timeline()?.preview(null);
    const key = this.lines()[move.index]?.key ?? '';
    if (say) this.announcement.set(this.transloco.translate('gantt.keyboard.cancelled', { key }));
  }

  /** The dependencies of the ticket of row `index`, changed without the mouse. */
  private async openDependencies(index: number): Promise<void> {
    const chart = this.chart();
    const line = chart?.lines[index];
    if (!chart || !line || line.kind === 'group') return;
    if (!line.editable) {
      this.announcement.set(this.transloco.translate('gantt.keyboard.readOnly', { key: line.key }));
      return;
    }
    this.cancelMove(false);
    const ref = (i: number): GanttTicketRef => ({ id: chart.lines[i].id, key: chart.lines[i].key, title: chart.lines[i].title });
    const { predecessors, successors } = dependenciesOf(chart, index);
    const data: GanttDependenciesDialogData = {
      ticket: ref(index),
      predecessors: predecessors.map((d) => ({ linkId: d.id, ticket: ref(d.from), lag: d.lag, violated: d.violated })),
      successors: successors.map((d) => ({ linkId: d.id, ticket: ref(d.to), lag: d.lag, violated: d.violated })),
      candidates: chart.lines.flatMap((other, i) => (other.kind === 'group' || i === index ? [] : [ref(i)])),
    };
    const changed = await firstValueFrom(
      this.dialog
        .open<GanttDependenciesDialog, GanttDependenciesDialogData, boolean>(GanttDependenciesDialog, {
          data,
          width: 'min(640px, 100vw)',
        })
        .afterClosed(),
    );
    if (this.destroyed) return;
    if (changed) this.refresh();
    this.focusRow(index);
  }

  /**
   * A date changed in the table view: that date only, as a resize would
   * (the assignments stay), with the version read.
   */
  protected async changeDate(change: GanttDateChange): Promise<void> {
    const line = this.lines()[change.index];
    if (!line || line.kind === 'group' || !line.editable || this.saving()) return;
    const to: NewDates =
      change.field === 'start' ? { startDate: change.date, dueDate: line.end } : { startDate: line.start, dueDate: change.date };
    // A milestone keeps one day.
    const dates: NewDates =
      line.kind === 'milestone'
        ? { startDate: line.start === null ? null : change.date, dueDate: line.end === null ? null : change.date }
        : to;
    await this.save(line, change.index, dates, { shift: 'none', force: false });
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
    if (!(await this.save(line, drag.row, to, choice))) this.timeline()?.clearDrag();
  }

  /**
   * Saves the new dates of the ticket of row `index`, with the version read
   * (If-Match); says whether they were saved.
   */
  private async save(line: GanttLine, index: number, to: NewDates, choice: RescheduleChoice): Promise<boolean> {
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
      if (this.chart()?.links.some((link) => link.from === index || link.to === index)) this.refresh();
      return true;
    } catch (error) {
      if (isApiProblem(error) && error.status === 412) {
        // Changed by someone else meanwhile (L12-US06): the chart as it is now, in place.
        this.notice.set({ error: true, text: this.transloco.translate('gantt.reschedule.changedMeanwhile', { ticket }) });
        this.refresh();
        return false;
      }
      const reason = this.transloco.translate(isApiProblem(error) ? error.translationKey : 'errors.unknown');
      this.notice.set({ error: true, text: this.transloco.translate('gantt.reschedule.refused', { ticket, reason }) });
      return false;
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
