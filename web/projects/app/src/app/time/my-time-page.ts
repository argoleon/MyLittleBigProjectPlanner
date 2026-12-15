import { Component, computed, effect, inject, resource, signal } from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatTableModule } from '@angular/material/table';
import { ActivatedRoute, Router, RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { map } from 'rxjs';
import {
  Api,
  ConfirmDialog,
  ConfirmDialogData,
  DurationPipe,
  EmptyState,
  ErrorState,
  LocalDatePipe,
  LocaleService,
  TimeEntry,
  deleteTimeEntry,
  errorTranslationKey,
  isApiProblem,
  isoWeek,
  listIssueTimeEntries,
  listMyTimeEntries,
  todayIn,
} from 'ui';

import { DayRow, EntryRow, MyTimeRow, rowsOf, shiftWeek, weekOf } from './my-time';
import { openTimeEntryDialog } from './time-entry-dialog';

/** Entries read per page: a week's worth, as a rule. */
export const PAGE_SIZE = 200;

/**
 * "My time" (L10-US03): the time the member logged over a week, Monday to
 * Sunday in their time zone, grouped by day with each day's total, the
 * week's total and its billable part. They move from week to week (the
 * week shown is in the address, `?week=`), and change or delete their
 * entries with the dialog of the ticket page; totals and the ticket's time
 * spent follow.
 */
@Component({
  selector: 'app-my-time-page',
  imports: [
    DurationPipe,
    EmptyState,
    ErrorState,
    LocalDatePipe,
    MatButtonModule,
    MatIconModule,
    MatProgressBarModule,
    MatTableModule,
    RouterLink,
    TranslocoPipe,
  ],
  templateUrl: './my-time-page.html',
  styleUrl: './my-time-page.scss',
})
export class MyTimePage {
  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);
  private readonly locale = inject(LocaleService);
  private readonly router = inject(Router);
  private readonly route = inject(ActivatedRoute);

  protected readonly columns = ['ticket', 'comment', 'duration', 'billable', 'actions'];
  protected readonly dayColumns = ['day'];

  private readonly today = computed(() => todayIn(this.locale.timeZone()));
  private readonly requested = toSignal(this.route.queryParamMap.pipe(map((params) => params.get('week'))), { initialValue: null });
  protected readonly week = computed(() => weekOf(this.today(), this.requested()));
  protected readonly weekNumber = computed(() => isoWeek(this.week().from));
  protected readonly isCurrentWeek = computed(() => this.week().from === weekOf(this.today()).from);

  protected readonly page = resource({
    params: () => this.week(),
    loader: ({ params }) => this.api.invoke(listMyTimeEntries, { from: params.from, to: params.to, limit: PAGE_SIZE }),
  });
  /** Entries of the pages read after the first ("Show more"). */
  private readonly more = signal<TimeEntry[]>([]);
  private readonly moreCursor = signal<string | null | undefined>(undefined);
  protected readonly entries = computed(() => (this.page.hasValue() ? [...this.page.value().items, ...this.more()] : []));
  protected readonly rows = computed(() => rowsOf(this.entries(), this.page.hasValue() ? this.page.value().days : []));
  protected readonly nextCursor = computed(() => {
    const more = this.moreCursor();
    if (more !== undefined) return more;
    return this.page.hasValue() ? this.page.value().nextCursor : null;
  });
  protected readonly total = computed(() => (this.page.hasValue() ? this.page.value().totalMinutes : 0));
  protected readonly billable = computed(() => (this.page.hasValue() ? this.page.value().billableMinutes : 0));
  protected readonly loadingMore = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  protected readonly isDay = (_: number, row: MyTimeRow): row is DayRow => row.kind === 'day';
  protected readonly isEntry = (_: number, row: MyTimeRow): row is EntryRow => row.kind === 'entry';
  protected readonly trackRow = (_: number, row: MyTimeRow) => (row.kind === 'day' ? `day:${row.date}` : row.entry.id);

  constructor() {
    // A page read again starts the list over.
    effect(() => {
      if (this.page.hasValue()) this.page.value();
      this.more.set([]);
      this.moreCursor.set(undefined);
    });
  }

  /** Shows the week `weeks` later (earlier when negative), or the current one with 0. */
  protected go(weeks: number): void {
    const week = weeks === 0 ? weekOf(this.today()) : shiftWeek(this.week(), weeks);
    this.errorKey.set(null);
    void this.router.navigate([], {
      relativeTo: this.route,
      queryParams: { week: week.from === weekOf(this.today()).from ? null : week.from },
      queryParamsHandling: 'merge',
    });
  }

  protected async showMore(): Promise<void> {
    const cursor = this.nextCursor();
    if (!cursor) return;
    const { from, to } = this.week();
    this.loadingMore.set(true);
    this.errorKey.set(null);
    try {
      const next = await this.api.invoke(listMyTimeEntries, { from, to, limit: PAGE_SIZE, cursor });
      this.more.update((entries) => [...entries, ...next.items]);
      this.moreCursor.set(next.nextCursor);
    } catch (error) {
      this.showError(error);
    } finally {
      this.loadingMore.set(false);
    }
  }

  /** Changes `entry` in the dialog of the ticket page, with the ticket's time spent and remaining work. */
  protected async edit(entry: TimeEntry): Promise<void> {
    this.errorKey.set(null);
    let ticket;
    try {
      ticket = await this.api.invoke(listIssueTimeEntries, { idOrKey: entry.issue.id, limit: 1 });
    } catch (error) {
      this.showError(error);
      return;
    }
    openTimeEntryDialog(this.dialog, {
      issue: entry.issue,
      entry,
      spentMinutes: ticket.totalMinutes,
      remainingMinutes: ticket.remainingMinutes,
      canEstimate: ticket.canEstimate,
    }).subscribe((saved) => {
      if (saved) this.page.reload();
    });
  }

  protected remove(entry: TimeEntry): void {
    const data: ConfirmDialogData = {
      titleKey: 'time.tab.removeTitle',
      messageKey: 'time.tab.removeMessage',
      confirmKey: 'time.tab.remove',
    };
    this.dialog
      .open<ConfirmDialog, ConfirmDialogData, boolean>(ConfirmDialog, { data, width: 'min(480px, 100vw)' })
      .afterClosed()
      .subscribe(async (confirmed) => {
        if (!confirmed) return;
        this.errorKey.set(null);
        try {
          await this.api.invoke(deleteTimeEntry, { id: entry.id, 'If-Match': `"${entry.version}"` });
          this.page.reload();
        } catch (error) {
          this.showError(error);
        }
      });
  }

  private showError(error: unknown): void {
    this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
  }
}
