import { Component, DestroyRef, computed, inject, input, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatTableModule } from '@angular/material/table';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  EmptyState,
  ErrorState,
  InstantPipe,
  LocaleService,
  TenantExport,
  errorTranslationKey,
  formatFileSize,
  formatNumber,
  isApiProblem,
  listPlatformTenantExports,
  listTenantExports,
  requestPlatformTenantExport,
  requestTenantExport,
} from 'ui';

/** How often the exports are read again while one is under way. */
export const TENANT_EXPORT_POLL_MS = 5_000;

/**
 * "Export" tab of the administration (specification §3 and §14, L18-US01):
 * the tenant admins ask for an archive of all the organization's data and
 * files, written in the background, and download it for 7 days. Also shown
 * to the platform super admins, for any organization (L18-US04).
 */
@Component({
  selector: 'app-export-tab',
  imports: [EmptyState, ErrorState, InstantPipe, MatButtonModule, MatIconModule, MatProgressBarModule, MatTableModule, TranslocoPipe],
  templateUrl: './export-tab.html',
  styleUrl: './export-tab.scss',
})
export class ExportTab {
  /** The organization the platform super admin looks at; none: the current one. */
  readonly organizationId = input<string>();

  private readonly api = inject(Api);
  private readonly locale = inject(LocaleService);

  protected readonly columns = ['when', 'status', 'contents', 'expires', 'download'];
  protected readonly exports = resource({
    params: () => ({ id: this.organizationId() }),
    loader: ({ params: { id } }) => (id ? this.api.invoke(listPlatformTenantExports, { id }) : this.api.invoke(listTenantExports)),
  });
  protected readonly items = computed<readonly TenantExport[]>(() => (this.exports.hasValue() ? this.exports.value().items : []));
  protected readonly underWay = computed(() => this.items().some((e) => e.status === 'queued' || e.status === 'running'));
  protected readonly requesting = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  constructor() {
    const timer = setInterval(() => {
      if (this.underWay()) this.exports.reload();
    }, TENANT_EXPORT_POLL_MS);
    inject(DestroyRef).onDestroy(() => clearInterval(timer));
  }

  protected size(bytes: number): string {
    return formatFileSize(bytes, this.locale.formattingLocale());
  }

  protected count(value: number | null): string {
    return formatNumber(value ?? 0, this.locale.formattingLocale());
  }

  protected async request(): Promise<void> {
    if (this.requesting() || this.underWay()) return;
    this.requesting.set(true);
    this.errorKey.set(null);
    try {
      const id = this.organizationId();
      await (id ? this.api.invoke(requestPlatformTenantExport, { id }) : this.api.invoke(requestTenantExport));
    } catch (error) {
      this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
    } finally {
      this.requesting.set(false);
      // Also after a refusal: another admin may have asked for one.
      this.exports.reload();
    }
  }
}
