import { Component, DestroyRef, computed, inject, resource, signal } from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { FormControl, ReactiveFormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatTableModule } from '@angular/material/table';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { debounceTime } from 'rxjs';
import {
  Api,
  EmptyState,
  ErrorState,
  InstantPipe,
  LocaleService,
  PlatformTenant,
  errorTranslationKey,
  formatFileSize,
  formatNumber,
  isApiProblem,
  listTenants,
} from 'ui';

import { OrganizationStatusChip } from './organization-status-chip';

/** Organizations are listed by pages of this size. */
export const ORGANIZATIONS_PAGE = 50;
/** How often the list is read again while an organization is being deleted. */
export const ORGANIZATIONS_POLL_MS = 5_000;

/**
 * "Organizations" tab of the platform administration (L18-US04): every
 * organization with its address, status and quotas; search; each opens its
 * settings. One being deleted stays listed until its data is gone.
 */
@Component({
  selector: 'app-organizations-tab',
  imports: [
    EmptyState,
    ErrorState,
    InstantPipe,
    MatButtonModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatProgressBarModule,
    MatTableModule,
    OrganizationStatusChip,
    ReactiveFormsModule,
    RouterLink,
    TranslocoPipe,
  ],
  templateUrl: './organizations-tab.html',
  styleUrl: './organizations-tab.scss',
})
export class OrganizationsTab {
  private readonly api = inject(Api);
  private readonly locale = inject(LocaleService);

  protected readonly columns = ['name', 'status', 'storage', 'rate', 'created'];
  protected readonly searchControl = new FormControl('', { nonNullable: true });
  private readonly typed = toSignal(this.searchControl.valueChanges.pipe(debounceTime(300)), { initialValue: '' });
  private readonly query = computed(() => this.typed().trim());
  /** Pages shown: read again together, so that the list stays as it is. */
  private readonly pages = signal(1);
  protected readonly loadingMore = signal(false);
  protected readonly moreErrorKey = signal<string | null>(null);

  private readonly list = resource({
    params: () => ({ q: this.query() }),
    loader: async ({ params, previous }) => {
      // Another search starts from its first page.
      if (previous.status !== 'reloading') this.pages.set(1);
      this.moreErrorKey.set(null);
      const items: PlatformTenant[] = [];
      let cursor: string | null | undefined;
      for (let page = 0; page < this.pages(); page++) {
        const read = await this.page(params.q, cursor);
        items.push(...read.items);
        cursor = read.nextCursor;
        if (!cursor) break;
      }
      return { q: params.q, items, nextCursor: cursor ?? null };
    },
  });
  /** What the list shows: as it was while it is read again. */
  protected readonly shown = computed(() => (this.list.hasValue() ? this.list.value() : null));
  protected readonly items = computed<readonly PlatformTenant[]>(() => this.shown()?.items ?? []);
  protected readonly error = this.list.error;
  protected readonly trackOrganization = (_: number, organization: PlatformTenant) => organization.id;

  constructor() {
    const timer = setInterval(() => {
      if (!this.loadingMore() && this.items().some((o) => o.status === 'deleting')) this.list.reload();
    }, ORGANIZATIONS_POLL_MS);
    inject(DestroyRef).onDestroy(() => clearInterval(timer));
  }

  protected reload(): void {
    this.list.reload();
  }

  protected async more(): Promise<void> {
    const shown = this.shown();
    if (!shown?.nextCursor || this.loadingMore()) return;
    this.loadingMore.set(true);
    this.moreErrorKey.set(null);
    try {
      const read = await this.page(shown.q, shown.nextCursor);
      // Searched or read again meanwhile: the list moved on.
      if (this.shown() !== shown) return;
      this.pages.update((pages) => pages + 1);
      this.list.set({ q: shown.q, items: [...shown.items, ...read.items], nextCursor: read.nextCursor });
    } catch (error) {
      this.moreErrorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
    } finally {
      this.loadingMore.set(false);
    }
  }

  private page(q: string, cursor: string | null | undefined) {
    return this.api.invoke(listTenants, { limit: ORGANIZATIONS_PAGE, ...(q ? { q } : {}), ...(cursor ? { cursor } : {}) });
  }

  protected size(bytes: number): string {
    return formatFileSize(bytes, this.locale.formattingLocale());
  }

  protected count(value: number): string {
    return formatNumber(value, this.locale.formattingLocale());
  }
}
