import { Component, computed, effect, inject, input, resource, signal, untracked } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import { Api, CountChart, CountChartLabels, ErrorState, LocaleService, countWithQuery, formatNumber } from 'ui';

import { chartSummary, countSlices } from './count-slices';
import { ChartSettings } from './dashboard-layout';

/**
 * The chart gadget (L14-US02): the tickets its query finds, counted per
 * value of a field, in bars or a ring; its biggest values, the rest as
 * "Others". A button shows the same counts as a table, for screen readers
 * and for reading exact figures.
 */
@Component({
  selector: 'app-chart-gadget',
  imports: [CountChart, ErrorState, MatButtonModule, MatIconModule, MatProgressBarModule, TranslocoPipe],
  template: `
    @if (counts.error()) {
      <ui-error-state [error]="counts.error()" [headingLevel]="3" (retry)="counts.reload()" />
    } @else if (!counts.hasValue()) {
      <mat-progress-bar mode="indeterminate" [attr.aria-label]="'state.loading' | transloco" />
    } @else if (counts.value().total === 0) {
      <p class="empty">{{ 'dashboards.kinds.chart.empty' | transloco }}</p>
    } @else {
      <div class="tools">
        <button
          matIconButton
          type="button"
          class="view-toggle"
          [attr.aria-pressed]="view() === 'table'"
          [attr.aria-label]="'dashboards.kinds.chart.asTable' | transloco"
          (click)="toggle()"
        >
          <mat-icon aria-hidden="true">{{ view() === 'table' ? 'bar_chart' : 'table' }}</mat-icon>
        </button>
      </div>
      <ui-count-chart [slices]="slices()" [type]="settings().chart" [labels]="labels()" [format]="format" [view]="view()" />
    }
  `,
  styleUrl: './chart-gadget.scss',
})
export class ChartGadget {
  /** The query whose tickets it counts. */
  readonly query = input.required<string>();
  readonly settings = input.required<ChartSettings>();
  /** Its title, as shown: what the chart is called. */
  readonly title = input.required<string>();
  /** Bumped when tickets changed: counts again. */
  readonly refresh = input(0);

  private readonly api = inject(Api);
  private readonly locale = inject(LocaleService);
  private readonly transloco = inject(TranslocoService);
  protected readonly view = signal<'chart' | 'table'>('chart');

  protected readonly counts = resource({
    params: () => ({ query: this.query(), settings: this.settings() }),
    loader: ({ params }) =>
      this.api.invoke(countWithQuery, {
        body: { query: params.query, groupBy: params.settings.groupBy, limit: params.settings.limit },
      }),
  });
  protected readonly slices = computed(() => {
    if (!this.counts.hasValue()) return [];
    return countSlices(this.counts.value(), {
      locale: this.locale.formattingLocale(),
      translate: (key, params) => this.transloco.translate<string>(key, params),
    });
  });
  protected readonly labels = computed<CountChartLabels>(() => {
    const field = this.settings().groupBy.field;
    const fieldKey = `search.fields.${field}`;
    const translated = this.transloco.translate<string>(fieldKey);
    return {
      summary: chartSummary(this.title(), this.slices(), this.locale.formattingLocale()),
      caption: this.title(),
      value: translated === fieldKey ? field : translated,
      count: this.transloco.translate<string>('dashboards.kinds.chart.tickets'),
    };
  });
  protected readonly format = (value: number) => formatNumber(value, this.locale.formattingLocale());

  constructor() {
    effect(() => {
      if (this.refresh() > 0) untracked(() => this.counts.reload());
    });
  }

  protected toggle(): void {
    this.view.update((view) => (view === 'chart' ? 'table' : 'chart'));
  }
}
