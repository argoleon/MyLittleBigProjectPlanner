import { Component, inject, input, resource } from '@angular/core';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, DurationPipe, EmptyState, ErrorState, LocalDatePipe, listResourceRecurringSeries } from 'ui';

import { SeriesSentence } from './series-sentence';

/**
 * The "Recurring tasks" tab of a resource's page (L11-US02): the series it
 * takes part in, on the projects the member sees, each with its project,
 * how it repeats and its duration, linking to the series.
 */
@Component({
  selector: 'app-resource-series',
  imports: [DurationPipe, EmptyState, ErrorState, LocalDatePipe, MatIconModule, MatProgressBarModule, RouterLink, SeriesSentence, TranslocoPipe],
  template: `
    @if (series.error()) {
      <ui-error-state [error]="series.error()" [headingLevel]="2" (retry)="series.reload()" />
    } @else if (!series.hasValue()) {
      <mat-progress-bar mode="indeterminate" [attr.aria-label]="'state.loading' | transloco" />
    } @else if (series.value().items.length === 0) {
      <ui-empty-state icon="event_repeat" [title]="'recurrence.resource.empty' | transloco" [message]="'recurrence.resource.emptyHint' | transloco" />
    } @else {
      <ul class="list" [attr.aria-label]="'recurrence.resourceTab' | transloco">
        @for (item of series.value().items; track item.id) {
          <li class="series">
            <mat-icon class="icon" aria-hidden="true">event_repeat</mat-icon>
            <div class="body">
              <a class="name" [routerLink]="['/recurring-series', item.id]">{{ item.summary }}</a>
              <app-series-sentence class="rule" [series]="item" />
              <span class="meta">
                <a [routerLink]="['/nodes', item.project.id]">{{ item.project.name }}</a>
                <span>{{ 'recurrence.card.from' | transloco: { date: (item.startsOn | localDate) } }}</span>
                <span>{{ item.durationMinutes | duration }}</span>
              </span>
            </div>
          </li>
        }
      </ul>
    }
  `,
  styleUrl: './series-card.scss',
})
export class ResourceSeries {
  readonly resourceId = input.required<string>();

  private readonly api = inject(Api);

  protected readonly series = resource({
    params: () => ({ id: this.resourceId() }),
    loader: ({ params }) => this.api.invoke(listResourceRecurringSeries, params),
  });
}
