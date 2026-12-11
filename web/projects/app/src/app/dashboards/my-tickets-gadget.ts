import { Component, effect, inject, input, resource, untracked } from '@angular/core';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, ErrorState, StatusChip, searchWithQuery } from 'ui';

import { chipCategory } from '../issues/issue-fields';

/** Tickets the gadget lists; the rest is one click away, in the search. */
export const MY_TICKETS_SHOWN = 20;

/**
 * The "My tickets" gadget (L14-US01): the unresolved tickets assigned to
 * the reader, the most urgent first, by running the gadget's query; each
 * opens its ticket, and the whole list opens in the search.
 */
@Component({
  selector: 'app-my-tickets-gadget',
  imports: [ErrorState, MatProgressBarModule, RouterLink, StatusChip, TranslocoPipe],
  template: `
    @if (tickets.error()) {
      <ui-error-state [error]="tickets.error()" [headingLevel]="3" (retry)="tickets.reload()" />
    } @else if (!tickets.hasValue()) {
      <mat-progress-bar mode="indeterminate" [attr.aria-label]="'state.loading' | transloco" />
    } @else if (tickets.value().items.length === 0) {
      <p class="empty">{{ 'dashboards.kinds.my_tickets.empty' | transloco }}</p>
    } @else {
      <ul class="tickets">
        @for (ticket of tickets.value().items; track ticket.id) {
          <li class="ticket">
            <a class="key" [routerLink]="['/issues', ticket.key]">{{ ticket.key }}</a>
            <span class="summary">{{ ticket.summary }}</span>
            <ui-status-chip [category]="chipCategory(ticket.status.category)" [label]="ticket.status.label ?? ticket.status.key" />
          </li>
        }
      </ul>
      <a class="all" routerLink="/search" [queryParams]="{ q: query() }">
        {{ 'dashboards.kinds.my_tickets.all' | transloco: { count: tickets.value().total ?? tickets.value().items.length } }}
      </a>
    }
  `,
  styleUrl: './my-tickets-gadget.scss',
})
export class MyTicketsGadget {
  /** The query the gadget runs. */
  readonly query = input.required<string>();
  /** Bumped when tickets changed: reads them again. */
  readonly refresh = input(0);

  private readonly api = inject(Api);
  protected readonly chipCategory = chipCategory;

  protected readonly tickets = resource({
    params: () => this.query(),
    loader: ({ params }) =>
      this.api.invoke(searchWithQuery, {
        body: { query: params, limit: MY_TICKETS_SHOWN, fields: ['key', 'summary', 'status'] },
      }),
  });

  constructor() {
    effect(() => {
      if (this.refresh() > 0) untracked(() => this.tickets.reload());
    });
  }
}
