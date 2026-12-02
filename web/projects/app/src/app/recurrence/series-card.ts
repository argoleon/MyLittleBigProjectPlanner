import { Component, inject, input, resource } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, DurationPipe, ErrorState, LocalDatePipe, RecurringSeries, listRecurringSeries } from 'ui';

import { openSeriesDialog } from './series-dialog';
import { Summary, summaryOf, weekdayDate } from './series-model';

/**
 * The recurring tasks of a project (L11-US01), on its page: each series
 * with how it repeats, from when, its duration and its resources; those
 * who may create tickets and assign resources there create one with the
 * "New recurring task" dialog.
 */
@Component({
  selector: 'app-series-card',
  imports: [DurationPipe, ErrorState, LocalDatePipe, MatButtonModule, MatIconModule, MatProgressBarModule, TranslocoPipe],
  templateUrl: './series-card.html',
  styleUrl: './series-card.scss',
})
export class SeriesCard {
  readonly projectId = input.required<string>();
  readonly projectKey = input.required<string>();
  readonly projectName = input.required<string>();

  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);

  protected readonly series = resource({
    params: () => ({ id: this.projectId() }),
    loader: ({ params }) => this.api.invoke(listRecurringSeries, params),
  });
  protected readonly weekdayDate = weekdayDate;

  protected summaryOf(series: RecurringSeries): Summary {
    return summaryOf(series);
  }

  protected resourceNames(series: RecurringSeries): string {
    return series.resources.map((r) => r.name).join(', ');
  }

  protected create(): void {
    openSeriesDialog(this.dialog, { projectId: this.projectId(), projectKey: this.projectKey(), projectName: this.projectName() }).subscribe(
      (created) => {
        if (created) this.series.reload();
      },
    );
  }
}
