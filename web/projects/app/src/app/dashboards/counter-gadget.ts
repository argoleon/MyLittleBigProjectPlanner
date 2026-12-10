import { Component, computed, effect, inject, input, resource, untracked } from '@angular/core';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, ErrorState, LocalNumberPipe, searchWithQuery } from 'ui';

import { QuerySource, searchLink } from './dashboard-layout';

/**
 * The counter gadget (L14-US02): how many tickets its query finds, in large
 * figures; a click opens them in the search (its saved filter, else its
 * query).
 */
@Component({
  selector: 'app-counter-gadget',
  imports: [ErrorState, LocalNumberPipe, MatProgressBarModule, RouterLink, TranslocoPipe],
  template: `
    @if (count.error()) {
      <ui-error-state [error]="count.error()" [headingLevel]="3" (retry)="count.reload()" />
    } @else if (!count.hasValue()) {
      <mat-progress-bar mode="indeterminate" [attr.aria-label]="'state.loading' | transloco" />
    } @else {
      @let total = count.value().total ?? 0;
      <a class="value" [routerLink]="link().path" [queryParams]="link().params" [attr.aria-label]="'dashboards.kinds.counter.open' | transloco: { count: (total | localNumber) }">
        {{ total | localNumber }}
      </a>
      @if (filterName(); as name) {
        <p class="source">{{ name }}</p>
      }
    }
  `,
  styleUrl: './counter-gadget.scss',
})
export class CounterGadget {
  /** The query it counts. */
  readonly query = input.required<string>();
  readonly source = input.required<QuerySource>();
  /** The saved filter it follows, by name. */
  readonly filterName = input<string | null>(null);
  /** Bumped when tickets changed: counts again. */
  readonly refresh = input(0);

  private readonly api = inject(Api);
  protected readonly link = computed(() => searchLink(this.source(), this.query()));
  protected readonly count = resource({
    params: () => this.query(),
    loader: ({ params }) => this.api.invoke(searchWithQuery, { body: { query: params, limit: 1, fields: ['id'] } }),
  });

  constructor() {
    effect(() => {
      if (this.refresh() > 0) untracked(() => this.count.reload());
    });
  }
}
