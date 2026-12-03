import { Component, inject, input, resource } from '@angular/core';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatTableModule } from '@angular/material/table';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  DurationPipe,
  ErrorState,
  LocalDatePipe,
  RecurringSeries,
  StatusChip,
  getRecurringSeries,
  listSeriesOccurrences,
} from 'ui';

import { chipCategory } from '../issues/issue-fields';
import { SeriesSentence } from './series-sentence';

/** Occurrences listed in each section. */
export const OCCURRENCES_SHOWN = 50;

/**
 * The page of a recurring series (L11-US02): its project, how it repeats,
 * from when to when, the duration of an occurrence and its resources; its
 * upcoming occurrences (the tickets created ahead over the tenant's window)
 * and its past ones, each with its ticket, status and assignee.
 */
@Component({
  selector: 'app-series-page',
  imports: [
    DurationPipe,
    ErrorState,
    LocalDatePipe,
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

  protected resourceNames(series: RecurringSeries): string {
    return series.resources.map((r) => r.name).join(', ');
  }
}
