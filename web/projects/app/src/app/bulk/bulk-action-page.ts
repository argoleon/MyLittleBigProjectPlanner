import { Component, DestroyRef, computed, inject, input, resource } from '@angular/core';
import { takeUntilDestroyed, toObservable } from '@angular/core/rxjs-interop';
import { MatProgressBar } from '@angular/material/progress-bar';
import { TranslocoPipe } from '@jsverse/transloco';
import { switchMap } from 'rxjs';
import { Api, ErrorState, LoadingState, Realtime, getBulkAction, isApiProblem } from 'ui';

import { BulkReport } from './bulk-report';

/** How often a running bulk action is looked at, to read it again when no signal can come. */
export const BULK_POLL_MS = 3_000;
/** Longest time a running bulk action goes unread while the real-time stream is open. */
export const BULK_FALLBACK_MS = 15_000;

/**
 * The report of a bulk action (L06-US08), where its notification leads:
 * gone after 7 days. While it runs (L15-US05), a progress bar, and the
 * report read again whenever the real-time stream says it moved on; read
 * every few seconds while the stream is cut, and now and then anyway.
 */
@Component({
  selector: 'app-bulk-action-page',
  imports: [BulkReport, ErrorState, LoadingState, MatProgressBar, TranslocoPipe],
  template: `
    @if (bulk.error(); as error) {
      <h1 class="title">{{ 'bulk.report.page' | transloco }}</h1>
      @if (gone(error)) {
        <p class="message" role="status">{{ 'bulk.report.gone' | transloco }}</p>
      } @else {
        <ui-error-state [error]="error" (retry)="bulk.reload()" />
      }
    } @else if (!bulk.hasValue()) {
      <ui-loading-state />
    } @else {
      @let b = bulk.value();
      <h1 class="title">{{ 'bulk.report.title.' + b.kind | transloco }}</h1>
      @if (b.status === 'running') {
        <div class="progress">
          <mat-progress-bar
            mode="determinate"
            [value]="percent()"
            [attr.aria-label]="'bulk.report.progress' | transloco: { processed: b.counts.processed, total: b.total }"
          />
          <p class="note" role="status">
            {{ 'bulk.report.progress' | transloco: { processed: b.counts.processed, total: b.total } }} ·
            {{ 'bulk.report.running' | transloco }}
          </p>
        </div>
      }
      <app-bulk-report [report]="b" />
    }
  `,
  styleUrl: './bulk-action-page.scss',
})
export class BulkActionPage {
  /** Id of the bulk action, from the route. */
  readonly id = input.required<string>();

  private readonly api = inject(Api);
  private readonly realtime = inject(Realtime);
  /** When the action was last asked for. */
  private readAt = Date.now();

  protected readonly bulk = resource({
    params: () => this.id(),
    loader: ({ params }) => {
      this.readAt = Date.now();
      return this.api.invoke(getBulkAction, { id: params });
    },
  });

  /** Share of the tickets processed, in percent. */
  protected readonly percent = computed(() => {
    const bulk = this.bulk.hasValue() ? this.bulk.value() : null;
    return bulk && bulk.total > 0 ? Math.round((bulk.counts.processed * 100) / bulk.total) : 0;
  });

  constructor() {
    toObservable(this.id)
      .pipe(
        switchMap((id) => this.realtime.bulk(id)),
        takeUntilDestroyed(),
      )
      .subscribe(() => {
        if (this.running()) this.bulk.reload();
      });
    const timer = setInterval(() => {
      if (!this.running()) return;
      if (!this.realtime.connected() || Date.now() - this.readAt >= BULK_FALLBACK_MS) this.bulk.reload();
    }, BULK_POLL_MS);
    inject(DestroyRef).onDestroy(() => clearInterval(timer));
  }

  protected gone(error: unknown): boolean {
    return isApiProblem(error) && error.status === 404;
  }

  private running(): boolean {
    return this.bulk.hasValue() && this.bulk.value().status === 'running';
  }
}
