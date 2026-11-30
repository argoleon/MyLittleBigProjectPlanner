import { Component, computed, inject, input, resource, signal } from '@angular/core';
import { MatButtonToggleModule } from '@angular/material/button-toggle';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatSelectModule } from '@angular/material/select';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import { Api, Board, ErrorState, LocaleService, Velocity, VelocityBar, VelocityChart, VelocityLabels, formatNumber, getBoardVelocity } from 'ui';

/** How many closed sprints the velocity may show. */
export const VELOCITY_LASTS = [3, 6, 9, 12] as const;

/** The bars of a velocity: a note on the sprints estimated in another unit. */
export function velocityBars(velocity: Velocity, note: (unit: string) => string): VelocityBar[] {
  return velocity.sprints.map((s) => {
    const comparable = s.committed !== null && s.committed !== undefined;
    return {
      id: s.sprint.id,
      label: s.sprint.name,
      committed: comparable ? (s.committed ?? null) : null,
      completed: comparable ? (s.completed ?? null) : null,
      note: comparable || !s.estimation ? null : note(s.estimation),
    };
  });
}

/**
 * The velocity of a Scrum board (mockup 18, L09-US05): what its last N
 * closed sprints committed to and completed, against their average, in the
 * board's estimation, as a chart or as a table.
 */
@Component({
  selector: 'app-velocity',
  imports: [ErrorState, MatButtonToggleModule, MatFormFieldModule, MatProgressBarModule, MatSelectModule, TranslocoPipe, VelocityChart],
  templateUrl: './velocity-card.html',
  styleUrl: './velocity-card.scss',
})
export class VelocityCard {
  readonly board = input.required<Board>();

  private readonly api = inject(Api);
  private readonly transloco = inject(TranslocoService);
  private readonly locale = inject(LocaleService);

  protected readonly lasts = VELOCITY_LASTS;
  protected readonly last = signal<number>(6);
  protected readonly velocity = resource({
    params: () => ({ id: this.board().id, last: this.last() }),
    loader: ({ params }) => this.api.invoke(getBoardVelocity, params),
  });
  protected readonly view = signal<'chart' | 'table'>('chart');

  protected readonly bars = computed<VelocityBar[]>(() =>
    this.velocity.hasValue()
      ? velocityBars(this.velocity.value(), (unit) =>
          this.transloco.translate('reports.velocity.otherUnit', { unit: this.transloco.translate(`reports.velocity.unit.${unit}`) }),
        )
      : [],
  );

  /** A value with the board's unit, in the reader's locale. */
  protected readonly format = (value: number): string => {
    const unit = this.velocity.hasValue() ? this.velocity.value().estimation : this.board().estimation;
    return this.transloco.translate(`boards.card.estimateShort.${unit}`, { value: formatNumber(value, this.locale.formattingLocale()) });
  };

  /** The average, as a sentence. */
  protected readonly sentence = computed(() => {
    if (!this.velocity.hasValue()) return '';
    const velocity = this.velocity.value();
    const average = velocity.average;
    if (average === null || average === undefined) {
      return this.transloco.translate('reports.velocity.noAverage', {
        unit: this.transloco.translate(`reports.velocity.unit.${velocity.estimation}`),
      });
    }
    return this.transloco.translate('reports.velocity.averageSentence', { value: this.format(average) });
  });

  protected readonly labels = computed<VelocityLabels>(() => {
    const t = (key: string, params?: Record<string, unknown>) => this.transloco.translate(key, params);
    return {
      summary: this.sentence(),
      sprint: t('reports.velocity.sprint'),
      committed: t('reports.velocity.committed'),
      completed: t('reports.velocity.completed'),
      average: t('reports.velocity.average'),
      caption: t('reports.velocity.caption', { count: this.bars().length }),
    };
  });
}
