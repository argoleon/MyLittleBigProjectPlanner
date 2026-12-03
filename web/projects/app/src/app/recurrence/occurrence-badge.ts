import { Component, inject, input, output, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatMenuModule } from '@angular/material/menu';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, IssueSeries, LocalDatePipe, StatusChip, errorTranslationKey, getRecurringSeries, isApiProblem } from 'ui';

import { changeSeries, deleteSeries } from './series-actions';

/**
 * The recurring series a ticket is an occurrence of (L11-US02), linking to
 * it; for those who may change the series (L11-US04), a menu to change it
 * or delete occurrences from this one: this occurrence, the following ones,
 * or all. Detached (edited on its own), it says so and offers nothing.
 * Missed (L11-US05), it says it is late, or was closed as not done.
 */
@Component({
  selector: 'app-occurrence-badge',
  imports: [LocalDatePipe, MatButtonModule, MatIconModule, MatMenuModule, RouterLink, StatusChip, TranslocoPipe],
  template: `
    @let link = series();
    <a class="series-badge" [routerLink]="['/recurring-series', link.id]">
      <mat-icon aria-hidden="true">event_repeat</mat-icon>
      {{ (link.detached ? 'recurrence.badgeDetached' : 'recurrence.badge') | transloco: { summary: link.summary, date: (link.occurrenceDate | localDate) } }}
    </a>
    @if (link.late) {
      <ui-status-chip category="late" class="late" />
    } @else if (link.notDone) {
      <ui-status-chip category="not_done" class="not-done" />
    }
    @if (!link.detached && full.value()?.canChange) {
      <button matIconButton type="button" class="series-menu" [matMenuTriggerFor]="menu" [attr.aria-label]="'recurrence.actions.label' | transloco">
        <mat-icon aria-hidden="true">more_vert</mat-icon>
      </button>
      <mat-menu #menu="matMenu">
        <button mat-menu-item type="button" class="change" (click)="change()">
          <mat-icon aria-hidden="true">edit_calendar</mat-icon>{{ 'recurrence.actions.change' | transloco }}
        </button>
        <button mat-menu-item type="button" class="delete" (click)="remove()">
          <mat-icon aria-hidden="true">event_busy</mat-icon>{{ 'recurrence.actions.delete' | transloco }}
        </button>
      </mat-menu>
    }
    @if (errorKey(); as key) {
      <span class="error" role="alert">{{ key | transloco }}</span>
    }
  `,
  styleUrl: './occurrence-badge.scss',
})
export class OccurrenceBadge {
  readonly series = input.required<IssueSeries>();
  /** The series changed: the ticket may have too. */
  readonly changed = output<void>();
  /** This ticket was deleted with occurrences of its series. */
  readonly removed = output<void>();

  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);

  /** The series itself, for those who may change it. */
  protected readonly full = resource({
    params: () => (this.series().detached ? undefined : { id: this.series().id }),
    loader: ({ params }) => this.api.invoke(getRecurringSeries, params),
  });
  protected readonly errorKey = signal<string | null>(null);

  protected async change(): Promise<void> {
    const series = this.full.value();
    if (!series) return;
    const changed = await changeSeries(this.dialog, series, this.series().occurrenceDate);
    if (changed) this.changed.emit();
  }

  protected async remove(): Promise<void> {
    const series = this.full.value();
    if (!series) return;
    this.errorKey.set(null);
    try {
      const choice = await deleteSeries(this.api, this.dialog, series, this.series().occurrenceDate);
      if (!choice) return;
      // From this one on, it is among those deleted (or detached, worked on).
      this.removed.emit();
    } catch (error) {
      this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
    }
  }
}
