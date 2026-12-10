import { Component, computed, effect, inject, input, linkedSignal, resource, untracked } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatTableModule } from '@angular/material/table';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, ErrorState, InstantPipe, LocalDatePipe, LocalNumberPipe, Priority, StatusChip, TypeChip, searchWithQuery } from 'ui';

import { chipCategory, chipKind } from '../issues/issue-fields';
import { LIST_COLUMNS, ListSettings, QuerySource, searchLink } from './dashboard-layout';

/** Where the pages of a list stand: the cursors of the pages seen, the one shown. */
interface Paging {
  readonly cursors: readonly (string | null)[];
  readonly index: number;
}

const FIRST_PAGE: Paging = { cursors: [null], index: 0 };

/**
 * The filter results gadget (L14-US02): the tickets its query finds that
 * the reader may see, in a table of the columns chosen, a page at a time;
 * the whole list opens in the search.
 */
@Component({
  selector: 'app-filter-results-gadget',
  imports: [
    ErrorState,
    InstantPipe,
    LocalDatePipe,
    LocalNumberPipe,
    MatButtonModule,
    MatIconModule,
    MatProgressBarModule,
    MatTableModule,
    Priority,
    RouterLink,
    StatusChip,
    TranslocoPipe,
    TypeChip,
  ],
  templateUrl: './filter-results-gadget.html',
  styleUrl: './filter-results-gadget.scss',
})
export class FilterResultsGadget {
  /** The query whose tickets it lists. */
  readonly query = input.required<string>();
  readonly settings = input.required<ListSettings>();
  /** What the table is called, for screen readers. */
  readonly title = input.required<string>();
  /** Bumped when tickets changed: the page shown is read again. */
  readonly refresh = input(0);

  private readonly api = inject(Api);
  protected readonly chipCategory = chipCategory;
  protected readonly chipKind = chipKind;

  protected readonly columns = computed(() => [...this.settings().columns]);
  protected readonly headers = new Map(LIST_COLUMNS.map((c) => [c.id, c.labelKey]));
  protected readonly link = computed(() => searchLink(this.settings() as QuerySource, this.query()));

  /** What resets the pages: the query and the page size. */
  private readonly basis = computed(() => `${this.settings().pageSize} ${this.query()}`);
  /** Back to the first page when the query or the page size changes. */
  private readonly paging = linkedSignal<string, Paging>({ source: this.basis, computation: () => FIRST_PAGE });
  protected readonly page = resource({
    params: () => {
      const paging = this.paging();
      const fields = [...new Set(['id', 'key', 'late', ...this.columns()])];
      return { query: this.query(), limit: this.settings().pageSize, cursor: paging.cursors[paging.index], fields };
    },
    loader: ({ params }) => this.api.invoke(searchWithQuery, { body: params }),
  });
  /** How many tickets match: the first page says. */
  protected readonly total = linkedSignal<string, number | null>({ source: this.basis, computation: () => null });
  /** The rows shown, counted from 1. */
  protected readonly range = computed(() => {
    if (!this.page.hasValue()) return null;
    const from = this.paging().index * this.settings().pageSize + 1;
    return { from, to: from + this.page.value().items.length - 1 };
  });
  protected readonly hasPrevious = computed(() => this.paging().index > 0);
  protected readonly hasNext = computed(() => this.page.hasValue() && this.page.value().nextCursor !== null);

  constructor() {
    effect(() => {
      if (!this.page.hasValue()) return;
      const total = this.page.value().total;
      if (total !== null) untracked(() => this.total.set(total));
    });
    effect(() => {
      if (this.refresh() > 0) untracked(() => this.page.reload());
    });
  }

  protected next(): void {
    const cursor = this.page.hasValue() ? this.page.value().nextCursor : null;
    if (cursor === null) return;
    this.paging.update(({ cursors, index }) => ({ cursors: [...cursors.slice(0, index + 1), cursor], index: index + 1 }));
  }

  protected previous(): void {
    this.paging.update((paging) => ({ ...paging, index: Math.max(0, paging.index - 1) }));
  }
}
