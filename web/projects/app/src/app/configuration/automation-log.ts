import { Component, computed, inject, input, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatSelectModule } from '@angular/material/select';
import { MatTableModule } from '@angular/material/table';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  Automation,
  AutomationRun,
  AutomationRunStatus,
  ErrorState,
  InstantPipe,
  errorTranslationKey,
  isApiProblem,
  listAutomationRuns,
} from 'ui';

import { RUN_STATUSES, Words, doneWords, failureWords } from './automations';

const PAGE_SIZE = 25;

/**
 * The log of the automations of a configuration (P02-US03), the last run
 * first: its ticket, its result, what it did or why it did nothing.
 */
@Component({
  selector: 'app-automation-log',
  imports: [
    ErrorState,
    InstantPipe,
    MatButtonModule,
    MatFormFieldModule,
    MatIconModule,
    MatProgressBarModule,
    MatSelectModule,
    MatTableModule,
    RouterLink,
    TranslocoPipe,
  ],
  styleUrl: './automation-log.scss',
  templateUrl: './automation-log.html',
})
export class AutomationLog {
  private readonly api = inject(Api);

  readonly configId = input.required<string>();
  readonly rules = input.required<readonly Automation[]>();
  readonly words = input.required<Words>();

  protected readonly columns = ['at', 'rule', 'ticket', 'status', 'detail'];
  protected readonly statuses = RUN_STATUSES;
  protected readonly automation = signal<string | undefined>(undefined);
  protected readonly status = signal<AutomationRunStatus | undefined>(undefined);
  private readonly more = signal<readonly AutomationRun[]>([]);
  /** Where the next page starts once one was added; undefined: after the first. */
  private readonly moreCursor = signal<string | null | undefined>(undefined);
  protected readonly loadingMore = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  private readonly query = computed(() => ({
    id: this.configId(),
    automation: this.automation(),
    status: this.status(),
    limit: PAGE_SIZE,
  }));
  protected readonly runs = resource({
    params: () => this.query(),
    loader: ({ params }) => {
      // Other filters start from their first page.
      this.more.set([]);
      this.moreCursor.set(undefined);
      this.errorKey.set(null);
      return this.api.invoke(listAutomationRuns, params);
    },
  });
  protected readonly rows = computed(() => [...(this.runs.hasValue() ? this.runs.value().items : []), ...this.more()]);
  protected readonly nextCursor = computed(() => {
    const more = this.moreCursor();
    if (more !== undefined) return more;
    return this.runs.hasValue() ? this.runs.value().nextCursor : null;
  });

  protected doneOf(run: AutomationRun): string[] {
    return run.actions.map((done) => doneWords(done, this.words()));
  }

  protected failureOf(run: AutomationRun): { reason: string; details: string[] } | null {
    return run.failure && failureWords(run.failure, this.words());
  }

  protected async loadMore(): Promise<void> {
    const cursor = this.nextCursor();
    if (!cursor || this.loadingMore()) return;
    const query = this.query();
    this.loadingMore.set(true);
    this.errorKey.set(null);
    try {
      const page = await this.api.invoke(listAutomationRuns, { ...query, cursor });
      // The filters changed meanwhile: these runs are not theirs.
      if (query !== this.query()) return;
      this.more.update((more) => [...more, ...page.items]);
      this.moreCursor.set(page.nextCursor);
    } catch (error) {
      this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
    } finally {
      this.loadingMore.set(false);
    }
  }
}
