import { Component, inject, input, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatTableModule } from '@angular/material/table';
import { Router, RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  DurationPipe,
  ErrorState,
  LocalDatePipe,
  RecurringSeries,
  StatusChip,
  errorTranslationKey,
  getRecurringSeries,
  isApiProblem,
  listSeriesOccurrences,
} from 'ui';

import { chipCategory } from '../issues/issue-fields';
import { changeSeries, deleteSeries } from './series-actions';
import { weekdayDate } from './series-model';
import { SeriesSentence } from './series-sentence';

/** Occurrences listed in each section. */
export const OCCURRENCES_SHOWN = 50;

/**
 * The page of a recurring series (L11-US02): its project, how it repeats,
 * from when to when, the duration of an occurrence and its resources; its
 * upcoming occurrences (the tickets created ahead over the tenant's window)
 * and its past ones, each with its ticket, status and assignee. Those who
 * may change it (L11-US04) change it, or delete occurrences from a day or
 * all of it; occurrences edited on their own say they are detached.
 */
@Component({
  selector: 'app-series-page',
  imports: [
    DurationPipe,
    ErrorState,
    LocalDatePipe,
    MatButtonModule,
    MatIconModule,
    MatProgressBarModule,
    MatTableModule,
    RouterLink,
    SeriesSentence,
    StatusChip,
    TranslocoPipe,
  ],
  templateUrl: './series-page.html',
  styleUrl: './series-page.scss',
})
export class SeriesPage {
  /** The series, from the route. */
  readonly id = input.required<string>();

  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);
  private readonly router = inject(Router);
  protected readonly errorKey = signal<string | null>(null);

  protected readonly series = resource({
    params: () => ({ id: this.id() }),
    loader: ({ params }) => this.api.invoke(getRecurringSeries, params),
  });
  protected readonly upcoming = resource({
    params: () => ({ id: this.id(), when: 'upcoming' as const, limit: OCCURRENCES_SHOWN }),
    loader: ({ params }) => this.api.invoke(listSeriesOccurrences, params),
  });
  protected readonly past = resource({
    params: () => ({ id: this.id(), when: 'past' as const, limit: OCCURRENCES_SHOWN }),
    loader: ({ params }) => this.api.invoke(listSeriesOccurrences, params),
  });
  protected readonly columns = ['date', 'ticket', 'status', 'assignee'];
  protected readonly chipCategory = chipCategory;
  protected readonly weekdayDate = weekdayDate;

  /** Changes the series; a split leads to the new one. */
  protected async change(series: RecurringSeries): Promise<void> {
    const changed = await changeSeries(this.dialog, series);
    if (!changed) return;
    if (changed.id !== series.id) await this.router.navigate(['/recurring-series', changed.id]);
    else this.reload();
  }

  /** Deletes occurrences; all of them lead back to the project. */
  protected async remove(series: RecurringSeries): Promise<void> {
    this.errorKey.set(null);
    try {
      const choice = await deleteSeries(this.api, this.dialog, series);
      if (!choice) return;
      if (choice.scope === 'all') await this.router.navigate(['/nodes', series.project.id]);
      else this.reload();
    } catch (error) {
      this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
    }
  }

  private reload(): void {
    this.series.reload();
    this.upcoming.reload();
    this.past.reload();
  }

  protected resourceNames(series: RecurringSeries): string {
    return series.resources.map((r) => r.name).join(', ');
  }
}
