import { Component, computed, inject, resource } from '@angular/core';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, ErrorState, LocaleService, TenantQuotasView, formatFileSize, formatNumber, getTenantQuotas } from 'ui';

/** A rate limit of the API, as the tab lists it. */
interface LimitRow {
  readonly key: 'tenant' | 'token' | 'user' | 'address';
  readonly perMinute: string;
}

/**
 * "Quotas" tab of the administration (mockup 09, specification §3 and §15,
 * L15-US06), read only: the rate limits of the API in force for the
 * organization (its own quota, set by the platform super admin, or the
 * default; the limits of each token, person and address) and the storage of
 * attachments against its quota. Tenant admins only.
 */
@Component({
  selector: 'app-quotas-tab',
  imports: [ErrorState, MatProgressBarModule, TranslocoPipe],
  templateUrl: './quotas-tab.html',
  styleUrl: './quotas-tab.scss',
})
export class QuotasTab {
  private readonly api = inject(Api);
  private readonly locale = inject(LocaleService);

  protected readonly quotas = resource({ loader: () => this.api.invoke(getTenantQuotas, {}) });

  protected readonly view = computed<TenantQuotasView | null>(() => (this.quotas.hasValue() ? this.quotas.value() : null));

  protected readonly limits = computed<readonly LimitRow[]>(() => {
    const api = this.view()?.api;
    if (!api) return [];
    const number = (value: number) => formatNumber(value, this.locale.formattingLocale());
    return [
      { key: 'tenant', perMinute: number(api.tenantPerMinute) },
      { key: 'token', perMinute: number(api.tokenPerMinute) },
      { key: 'user', perMinute: number(api.userPerMinute) },
      { key: 'address', perMinute: number(api.addressPerMinute) },
    ];
  });

  /** The storage used and its quota, as people read sizes. */
  protected readonly storage = computed(() => {
    const storage = this.view()?.storage;
    if (!storage) return null;
    const size = (bytes: number) => formatFileSize(bytes, this.locale.formattingLocale());
    const quota = storage.quotaBytes ?? null;
    return {
      used: size(storage.usedBytes),
      quota: quota === null ? null : size(quota),
      percent: quota === null ? null : Math.min(100, Math.round((storage.usedBytes / quota) * 100)),
    };
  });
}
