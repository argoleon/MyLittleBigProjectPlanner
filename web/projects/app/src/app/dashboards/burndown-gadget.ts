import { Component, computed, effect, inject, input, resource, signal, untracked } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { RouterLink } from '@angular/router';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import {
  Api,
  BurndownChart,
  BurndownLabels,
  BurndownPoint,
  ErrorState,
  GadgetBoard,
  LocaleService,
  formatLocalDate,
  formatNumber,
  getSprintBurndown,
  listSprints,
} from 'ui';

import { burndownSummary } from '../boards/burndown-summary';

/**
 * The burndown gadget (L14-US03): the active sprint of a Scrum board, in
 * the points or hours the board counts, the same chart as the board's
 * reports, which its "Detail" link opens. Small (a column wide or a row
 * high), it shows what remains of what was committed instead. Either way
 * a button shows the days as a table. Without an active sprint, it says so
 * and links to the board.
 */
@Component({
  selector: 'app-burndown-gadget',
  imports: [BurndownChart, ErrorState, MatButtonModule, MatIconModule, MatProgressBarModule, RouterLink, TranslocoPipe],
  template: `
    @if (sprints.error() || burndown.error(); as error) {
      <ui-error-state [error]="error" [headingLevel]="3" (retry)="reload()" />
    } @else if (!sprints.hasValue() || (sprint() && !burndown.hasValue())) {
      <mat-progress-bar mode="indeterminate" [attr.aria-label]="'state.loading' | transloco" />
    } @else if (!sprint()) {
      <p class="empty">{{ 'dashboards.kinds.burndown.none' | transloco: { board: board().name } }}</p>
      <a class="open-board" [routerLink]="['/boards', board().id]">{{ 'dashboards.kinds.burndown.openBoard' | transloco }}</a>
    } @else if (burndown.hasValue()) {
      <div class="tools">
        <p class="sprint">{{ 'dashboards.kinds.burndown.sprint' | transloco: { sprint: burndown.value().sprint.name, board: board().name } }}</p>
        <a
          class="detail"
          [routerLink]="['/boards', board().id]"
          [queryParams]="{ view: 'reports' }"
          [attr.aria-label]="'dashboards.kinds.burndown.detailOf' | transloco: { board: board().name }"
          >{{ 'dashboards.kinds.burndown.detail' | transloco }}</a
        >
        <button
          matIconButton
          type="button"
          class="view-toggle"
          [attr.aria-pressed]="view() === 'table'"
          [attr.aria-label]="'dashboards.kinds.burndown.asTable' | transloco"
          (click)="toggle()"
        >
          <mat-icon aria-hidden="true">{{ view() === 'table' ? 'show_chart' : 'table' }}</mat-icon>
        </button>
      </div>
      @if (compact() && view() === 'chart') {
        <p class="figure">
          <span class="value">{{ format(summary()!.remaining) }}</span>
          <span class="context">{{ 'dashboards.kinds.burndown.ofCommitted' | transloco: { committed: format(burndown.value().start), end: endDate() } }}</span>
        </p>
      } @else {
        <ui-burndown-chart
          [start]="burndown.value().start"
          [days]="points()"
          [labels]="labels()"
          [format]="format"
          [dateLabel]="dateLabel"
          [view]="view()"
        />
      }
    }
  `,
  styleUrl: './burndown-gadget.scss',
})
export class BurndownGadget {
  /** The Scrum board whose active sprint burns down. */
  readonly board = input.required<GadgetBoard>();
  /** Drawn small: the key figure instead of the chart. */
  readonly compact = input(false);
  /** Bumped when tickets changed: reads the burndown again. */
  readonly refresh = input(0);

  private readonly api = inject(Api);
  private readonly transloco = inject(TranslocoService);
  private readonly locale = inject(LocaleService);
  protected readonly view = signal<'chart' | 'table'>('chart');

  /** The board's open sprints, the active one first. */
  protected readonly sprints = resource({
    params: () => this.board().id,
    loader: ({ params }) => this.api.invoke(listSprints, { id: params, state: 'open' }),
  });
  protected readonly sprint = computed(() => (this.sprints.hasValue() ? (this.sprints.value().items.find((s) => s.state === 'active') ?? null) : null));
  protected readonly burndown = resource({
    params: () => this.sprint()?.id,
    loader: ({ params }) => this.api.invoke(getSprintBurndown, { id: params }),
  });

  protected readonly points = computed<BurndownPoint[]>(() =>
    this.burndown.hasValue()
      ? this.burndown.value().days.map((d) => ({ date: d.date, ideal: d.ideal, remaining: d.remaining ?? null, working: d.working }))
      : [],
  );
  protected readonly summary = computed(() => (this.burndown.hasValue() ? burndownSummary(this.burndown.value()) : null));
  protected readonly endDate = computed(() => {
    const end = this.burndown.hasValue() ? this.burndown.value().sprint.endDate : null;
    return end ? this.dateLabel(end) : '–';
  });

  /** A value with the board's unit, in the reader's locale. */
  protected readonly format = (value: number): string => {
    const unit = this.burndown.hasValue() ? this.burndown.value().estimation : this.board().estimation;
    return this.transloco.translate(`boards.card.estimateShort.${unit}`, { value: formatNumber(value, this.locale.formattingLocale()) });
  };
  protected readonly dateLabel = (date: string): string =>
    formatLocalDate(date, this.locale.formattingLocale(), { day: 'numeric', month: 'short' });

  protected readonly labels = computed<BurndownLabels>(() => {
    const name = this.burndown.hasValue() ? this.burndown.value().sprint.name : '';
    const t = (key: string, params?: Record<string, unknown>) => this.transloco.translate<string>(key, params);
    return {
      summary: this.sentence(),
      remaining: t('reports.burndown.remaining'),
      ideal: t('reports.burndown.ideal'),
      date: t('reports.burndown.day'),
      caption: t('reports.burndown.caption', { name }),
    };
  });

  constructor() {
    effect(() => {
      if (this.refresh() > 0) untracked(() => this.reload());
    });
  }

  protected reload(): void {
    this.sprints.reload();
    this.burndown.reload();
  }

  protected toggle(): void {
    this.view.update((view) => (view === 'chart' ? 'table' : 'chart'));
  }

  /** Where the last known day stands, as a sentence. */
  private sentence(): string {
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
