import { Component, computed, inject, input, linkedSignal, resource, signal } from '@angular/core';
import { MatButtonToggleModule } from '@angular/material/button-toggle';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatSelectModule } from '@angular/material/select';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import {
  Api,
  Board,
  BurndownChart,
  BurndownLabels,
  BurndownPoint,
  ErrorState,
  LocaleService,
  formatLocalDate,
  formatNumber,
  getSprintBurndown,
  listSprints,
} from 'ui';

import { burndownSummary, defaultSprint } from './burndown-summary';
import { VersionsCard } from '../versions/versions-card';
import { VelocityCard } from './velocity-card';

/**
 * The reports of a Scrum board (mockup 18): the burndown of its active
 * sprint, or of a sprint it closed (L09-US04): what remained each day
 * against the ideal line, in the board's estimation, as a chart or as a
 * table, with where the last day stands; its velocity (L09-US05); and,
 * on a project, the project's versions (L09-US06).
 */
@Component({
  selector: 'app-reports',
  imports: [BurndownChart, ErrorState, MatButtonToggleModule, MatFormFieldModule, MatProgressBarModule, MatSelectModule, TranslocoPipe, VelocityCard, VersionsCard],
  templateUrl: './reports-view.html',
  styleUrl: './reports-view.scss',
})
export class ReportsView {
  readonly board = input.required<Board>();

  private readonly api = inject(Api);
  private readonly transloco = inject(TranslocoService);
  private readonly locale = inject(LocaleService);

  /** The sprints that started, the active one first, then the last closed. */
  protected readonly sprints = resource({
    params: () => this.board().id,
    loader: async ({ params }) => (await this.api.invoke(listSprints, { id: params })).items.filter((s) => s.state !== 'future'),
  });
  protected readonly sprintId = linkedSignal<string | null>(() => (this.sprints.hasValue() ? (defaultSprint(this.sprints.value())?.id ?? null) : null));
  protected readonly burndown = resource({
    params: () => this.sprintId() ?? undefined,
    loader: ({ params }) => this.api.invoke(getSprintBurndown, { id: params }),
  });
  protected readonly view = signal<'chart' | 'table'>('chart');

  protected readonly points = computed<BurndownPoint[]>(() =>
    this.burndown.hasValue()
      ? this.burndown.value().days.map((d) => ({ date: d.date, ideal: d.ideal, remaining: d.remaining ?? null, working: d.working }))
      : [],
  );
  protected readonly summary = computed(() => (this.burndown.hasValue() ? burndownSummary(this.burndown.value()) : null));

  /** A value with the board's unit, in the reader's locale. */
  protected readonly format = (value: number): string => {
    const unit = this.burndown.hasValue() ? this.burndown.value().estimation : this.board().estimation;
    return this.transloco.translate(`boards.card.estimateShort.${unit}`, { value: formatNumber(value, this.locale.formattingLocale()) });
  };
  protected readonly dateLabel = (date: string): string =>
    formatLocalDate(date, this.locale.formattingLocale(), { day: 'numeric', month: 'short' });

  protected readonly labels = computed<BurndownLabels>(() => {
    const summary = this.summary();
    const name = this.burndown.hasValue() ? this.burndown.value().sprint.name : '';
    const t = (key: string, params?: Record<string, unknown>) => this.transloco.translate(key, params);
    return {
      summary: summary ? this.sentence() : '',
      remaining: t('reports.burndown.remaining'),
      ideal: t('reports.burndown.ideal'),
      date: t('reports.burndown.day'),
      caption: t('reports.burndown.caption', { name }),
    };
  });

  /** Where the last known day stands, as a sentence. */
  protected sentence(): string {
    const summary = this.summary();
    if (!summary) return '';
    if (!summary.date) return this.transloco.translate('reports.burndown.notYet', { remaining: this.format(summary.remaining) });
    return this.transloco.translate(`reports.burndown.position.${summary.position}`, {
      remaining: this.format(summary.remaining),
      date: this.dateLabel(summary.date),
      gap: this.format(summary.gap),
    });
  }
}
