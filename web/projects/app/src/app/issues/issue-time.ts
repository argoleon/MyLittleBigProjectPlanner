import { Component, computed, effect, inject, input, output, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  ConfirmDialog,
  ConfirmDialogData,
  DurationPipe,
  ErrorState,
  Issue,
  LocalDatePipe,
  TimeEntry,
  deleteTimeEntry,
  errorTranslationKey,
  isApiProblem,
  listIssueTimeEntries,
} from 'ui';

import { openTimeEntryDialog } from '../time/time-entry-dialog';

/** Entries read per page. */
export const PAGE_SIZE = 50;

/** A ticket's remaining work in minutes, and whether the member may re-estimate it. */
export interface Estimate {
  readonly remainingMinutes: number | null;
  readonly canEstimate: boolean;
}

/**
 * The time logged on a ticket (mockup 03, L10-US01): its time spent and
 * billable part, then each entry, newest day first, with who logged it,
 * the day, the duration, billable or not, where it came from and its
 * comment. Those who may log time log it here; authors and project
 * administrators change and delete entries. Shown in the Time spent tab of
 * the ticket page, which tells the total (`totalChange`).
 */
@Component({
  selector: 'app-issue-time',
  imports: [DurationPipe, ErrorState, LocalDatePipe, MatButtonModule, MatIconModule, MatProgressBarModule, TranslocoPipe],
  templateUrl: './issue-time.html',
  styleUrl: './issue-time.scss',
})
export class IssueTime {
  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);

  readonly issue = input.required<Issue>();
  /** Bumped when the ticket changed elsewhere, or time was logged from the page: read again. */
  readonly refresh = input(0);

  protected readonly page = resource({
    params: () => ({ id: this.issue().id, refresh: this.refresh() }),
    loader: ({ params }) => this.api.invoke(listIssueTimeEntries, { idOrKey: params.id, limit: PAGE_SIZE }),
  });
  /** Entries of the pages read after the first ("Show more"). */
  private readonly more = signal<TimeEntry[]>([]);
  private readonly moreCursor = signal<string | null | undefined>(undefined);
  protected readonly entries = computed(() => (this.page.hasValue() ? [...this.page.value().items, ...this.more()] : []));
  /** The cursor of the next page; none on the last. */
  protected readonly nextCursor = computed(() => {
    const more = this.moreCursor();
    if (more !== undefined) return more;
    return this.page.hasValue() ? this.page.value().nextCursor : null;
  });
  protected readonly total = computed(() => (this.page.hasValue() ? this.page.value().totalMinutes : 0));
  protected readonly billable = computed(() => (this.page.hasValue() ? this.page.value().billableMinutes : 0));
  protected readonly canLog = computed(() => this.page.hasValue() && this.page.value().canLog);
  protected readonly loadingMore = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  /** The ticket's time spent in minutes, for the tab's label and the details. */
  readonly totalChange = output<number>();
  /** Whether the member may log time on the ticket, for the page's action. */
  readonly canLogChange = output<boolean>();
  /** The ticket's remaining work and whether the member may re-estimate it, for the details (L10-US02). */
  readonly estimateChange = output<Estimate>();
  /** Time was logged or an entry changed: the history, and maybe the remaining work, changed. */
  readonly changed = output<void>();

  constructor() {
    effect(() => {
      if (!this.page.hasValue()) return;
      const page = this.page.value();
      this.totalChange.emit(page.totalMinutes);
      this.canLogChange.emit(page.canLog);
      this.estimateChange.emit({ remainingMinutes: page.remainingMinutes, canEstimate: page.canEstimate });
    });
    // A page read again starts the list over.
    effect(() => {
      if (this.page.hasValue()) this.page.value();
      this.more.set([]);
      this.moreCursor.set(undefined);
    });
  }

  protected async showMore(): Promise<void> {
    const cursor = this.nextCursor();
    if (!cursor) return;
    this.loadingMore.set(true);
    this.errorKey.set(null);
    try {
      const next = await this.api.invoke(listIssueTimeEntries, { idOrKey: this.issue().id, limit: PAGE_SIZE, cursor });
      this.more.update((entries) => [...entries, ...next.items]);
      this.moreCursor.set(next.nextCursor);
    } catch (error) {
      this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
    } finally {
      this.loadingMore.set(false);
    }
  }

  protected log(): void {
    this.open(undefined);
  }

  protected edit(entry: TimeEntry): void {
    this.open(entry);
  }

  private open(entry: TimeEntry | undefined): void {
    const issue = this.issue();
    const page = this.page.hasValue() ? this.page.value() : null;
    openTimeEntryDialog(this.dialog, {
      issue,
      entry,
      spentMinutes: this.total(),
      remainingMinutes: page?.remainingMinutes ?? null,
      canEstimate: page?.canEstimate ?? false,
    }).subscribe((saved) => {
      if (!saved) return;
      this.page.reload();
      this.changed.emit();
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
          this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
        }
      });
  }
}
