import { Component, computed, effect, inject, input, resource, signal, untracked } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { RouterLink } from '@angular/router';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import { Api, ErrorState, GadgetTeam, LocaleService, getWorkloadHeatmap, toLocalDate } from 'ui';

import { buildModel } from '../workload/heatmap-model';
import { followWorkload } from '../workload/workload-refresh';
import { heatmapRange } from './dashboard-layout';

/**
 * The workload mini-heatmap (L14-US03): a team's occupation rate per
 * resource and week, from this week on, colored as the full heatmap
 * (overloads outlined, time on tickets the reader does not see, such as a
 * confidential project's, hatched and told as busy time without detail),
 * with a last row of averages. It is a data table, its cells described in
 * full to screen readers; its link opens the full heatmap on the team.
 * Small (a column wide or a row high), it shows this week's average and
 * the overloads instead, the table one button away. It follows the changes
 * of the workload as they happen (L18-US02).
 */
@Component({
  selector: 'app-workload-heatmap-gadget',
  imports: [ErrorState, MatButtonModule, MatIconModule, MatProgressBarModule, RouterLink, TranslocoPipe],
  templateUrl: './workload-heatmap-gadget.html',
  styleUrl: './workload-heatmap-gadget.scss',
})
export class WorkloadHeatmapGadget {
  readonly team = input.required<GadgetTeam>();
  /** Weeks shown, this one first. */
  readonly weeks = input.required<number>();
  /** Drawn small: the key figures instead of the table. */
  readonly compact = input(false);
  /** Bumped when tickets changed: reads the load again. */
  readonly refresh = input(0);

  private readonly api = inject(Api);
  private readonly transloco = inject(TranslocoService);
  private readonly locale = inject(LocaleService);
  private readonly today = toLocalDate(new Date());
  protected readonly view = signal<'chart' | 'table'>('chart');

  protected readonly range = computed(() => heatmapRange(this.today, this.weeks()));
  protected readonly heatmap = resource({
    params: () => ({ teamId: this.team().id, ...this.range() }),
    loader: ({ params }) => this.api.invoke(getWorkloadHeatmap, { scale: 'week', from: params.from, to: params.to, teamId: params.teamId }),
  });
  protected readonly model = computed(() =>
    this.heatmap.hasValue()
      ? buildModel(this.heatmap.value(), this.locale.formattingLocale(), (key, params) => this.transloco.translate<string>(key, params))
      : null,
  );
  protected readonly teamName = computed(() => this.team().name ?? '');
  /** This week's average occupation, as shown. */
  protected readonly rate = computed(() => {
    const cells = this.model()?.cells ?? [];
    return cells.length > 0 ? cells[cells.length - 1][0]?.text : '–';
  });
  protected readonly overloads = computed(() => {
    const count = this.model()?.overloads ?? 0;
    return count === 0
      ? this.transloco.translate<string>('dashboards.kinds.workload_heatmap.noOverload')
      : this.transloco.translate<string>('dashboards.kinds.workload_heatmap.overloads', { count });
  });
  /** This week's header: `W50`. */
  protected readonly thisWeek = computed(() => this.model()?.columns[0]?.label ?? '');

  constructor() {
    const readAgain = followWorkload(this.range, () => [this.heatmap]);
    effect(() => {
      if (this.refresh() > 0) untracked(readAgain);
    });
  }

  protected toggle(): void {
    this.view.update((view) => (view === 'chart' ? 'table' : 'chart'));
  }
}
