import { Component, computed, effect, inject, input, resource, signal, untracked } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { FormControl, FormGroup, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatButtonToggleModule } from '@angular/material/button-toggle';
import { MatDialog } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatSelectModule } from '@angular/material/select';
import { Router, RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  ErrorState,
  LANGUAGES,
  LANGUAGE_NAMES,
  OverloadMode,
  PlatformTenant,
  createTenant,
  errorTranslationKey,
  fieldErrorTranslationKey,
  getCurrentTenant,
  getTenant,
  isApiProblem,
  knownTimeZones,
  updateTenant,
} from 'ui';

import { ExportTab } from '../admin/export-tab';
import { WeekHours, hoursText, weekHoursForm, weekHoursValue } from '../capacity/week-hours';
import { slugFromName } from '../portals/portals';
import { DeleteOrganizationDialog } from './delete-organization-dialog';
import { FirstAdminCard } from './first-admin-card';
import { OrganizationStatusChip } from './organization-status-chip';
import { ORGANIZATION_NAME_MAX, ORGANIZATION_SLUG_MAX, ORGANIZATION_SLUG_PATTERN, quotaInBytes, quotaInGigabytes } from './platform';

/** Seven hours a day, Monday to Friday: what the API gives a new organization. */
const DEFAULT_WEEK = [420, 420, 420, 420, 420, 0, 0];

/**
 * An organization, for the platform super admins (specification §3,
 * L18-US04): `/platform/organizations/new` creates one, `/:id` changes its
 * settings and quotas, invites its first admin, exports it or deletes it. Its identifier, in its
 * address, never changes.
 */
@Component({
  selector: 'app-organization-page',
  imports: [
    ErrorState,
    ExportTab,
    FirstAdminCard,
    MatButtonModule,
    MatButtonToggleModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatProgressBarModule,
    MatSelectModule,
    OrganizationStatusChip,
    ReactiveFormsModule,
    RouterLink,
    TranslocoPipe,
    WeekHours,
  ],
  templateUrl: './organization-page.html',
  styleUrl: './organization-page.scss',
})
export class OrganizationPage {
  /** Of the route; none for a new organization. */
  readonly id = input<string>();

  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);
  private readonly router = inject(Router);
  private readonly idempotencyKey = crypto.randomUUID();

  protected readonly languages = LANGUAGES;
  protected readonly languageNames = LANGUAGE_NAMES;
  protected readonly nameMax = ORGANIZATION_NAME_MAX;
  protected readonly slugMax = ORGANIZATION_SLUG_MAX;

  protected readonly loaded = resource({
    params: () => this.id(),
    loader: ({ params }) => this.api.invoke(getTenant, { id: params }),
  });
  /** The organization of the session, which cannot be deleted from itself. */
  private readonly current = resource({ loader: () => this.api.invoke(getCurrentTenant) });
  protected readonly organization = signal<PlatformTenant | null>(null);
  protected readonly isCurrent = computed(() => this.current.hasValue() && this.current.value().id === this.organization()?.id);
  /** The zones this browser knows, and the organization's. */
  protected readonly timeZones = computed(() => {
    const zones = knownTimeZones();
    const own = this.organization()?.timeZone;
    return own && !zones.includes(own) ? [own, ...zones] : zones;
  });

  protected readonly form = new FormGroup({
    name: new FormControl('', { nonNullable: true, validators: [Validators.required, Validators.pattern(/\S/), Validators.maxLength(ORGANIZATION_NAME_MAX)] }),
    slug: new FormControl('', { nonNullable: true, validators: [Validators.required, Validators.pattern(ORGANIZATION_SLUG_PATTERN)] }),
    defaultLocale: new FormControl('fr', { nonNullable: true }),
    timeZone: new FormControl('Europe/Paris', { nonNullable: true, validators: Validators.required }),
    week: weekHoursForm(DEFAULT_WEEK),
    tolerance: new FormControl(0, { nonNullable: true, validators: [Validators.required, Validators.min(0), Validators.max(100)] }),
    mode: new FormControl<OverloadMode>('blocking', { nonNullable: true }),
    storage: new FormControl<number | null>(null, Validators.min(0.000000001)),
    rate: new FormControl<number | null>(null, [Validators.min(1), Validators.max(1_000_000)]),
  });
  /** Typed by hand: the name no longer suggests it. */
  protected slugEdited = false;
  protected readonly saving = signal(false);
  protected readonly notice = signal<{ ok: boolean; messageKey: string } | null>(null);

  constructor() {
    effect(() => {
      const id = this.id();
      const loaded = this.loaded.hasValue() ? this.loaded.value() : null;
      untracked(() => {
        if (!id) this.organization.set(null);
        else if (loaded) this.fill(loaded);
      });
    });
    this.form.controls.name.valueChanges.pipe(takeUntilDestroyed()).subscribe((name) => {
      if (!this.id() && !this.slugEdited) this.form.controls.slug.setValue(slugFromName(name));
    });
  }

  private fill(organization: PlatformTenant): void {
    this.organization.set(organization);
    const { controls } = this.form;
    controls.name.setValue(organization.name);
    controls.slug.setValue(organization.slug);
    controls.defaultLocale.setValue(organization.defaultLocale);
    controls.timeZone.setValue(organization.timeZone);
    controls.week.controls.forEach((control, day) => control.setValue(hoursText(organization.defaultCapacityMinutes[day] ?? 0)));
    controls.tolerance.setValue(organization.overloadTolerancePercent);
    controls.mode.setValue(organization.overloadMode);
    controls.storage.setValue(quotaInGigabytes(organization.storageQuotaBytes));
    controls.rate.setValue(organization.apiRateLimitPerMinute);
    this.form.markAsPristine();
    // Its address: never changed. Nothing changes once its deletion started.
    if (organization.status === 'deleting') this.form.disable();
    else this.form.enable();
    controls.slug.disable();
  }

  protected async save(): Promise<void> {
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    if (this.saving()) return;
    this.saving.set(true);
    this.notice.set(null);
    const value = this.form.getRawValue();
    const settings = {
      name: value.name.trim(),
      defaultLocale: value.defaultLocale,
      timeZone: value.timeZone,
      defaultCapacityMinutes: weekHoursValue(this.form.controls.week),
      overloadTolerancePercent: value.tolerance,
      overloadMode: value.mode,
      storageQuotaBytes: quotaInBytes(value.storage),
      apiRateLimitPerMinute: value.rate,
    };
    const organization = this.organization();
    try {
      if (organization) {
        const saved = await this.api.invoke(updateTenant, {
          id: organization.id,
          'If-Match': `"${organization.version}"`,
          body: settings,
        });
        this.fill(saved);
        this.notice.set({ ok: true, messageKey: 'platform.organization.saved' });
      } else {
        const created = await this.api.invoke(createTenant, {
          'Idempotency-Key': this.idempotencyKey,
          body: { slug: value.slug, ...settings },
        });
        await this.router.navigate(['/platform/organizations', created.id], { replaceUrl: true });
      }
    } catch (error) {
      this.notice.set({ ok: false, messageKey: this.place(error) });
    } finally {
      this.saving.set(false);
    }
  }

  /** Field errors on their field; the message of the whole error. */
  private place(error: unknown): string {
    if (!isApiProblem(error)) return errorTranslationKey('unknown');
    const { controls } = this.form;
    const byField: Record<string, FormControl | undefined> = {
      name: controls.name,
      slug: controls.slug,
      defaultLocale: controls.defaultLocale,
      timeZone: controls.timeZone,
      overloadTolerancePercent: controls.tolerance,
      storageQuotaBytes: controls.storage,
      apiRateLimitPerMinute: controls.rate,
    };
    for (const { field, code } of error.fieldErrors) {
      const day = /^defaultCapacityMinutes\.(\d)$/.exec(field);
      const control = day ? controls.week.at(Number(day[1])) : byField[field];
      control?.setErrors({ api: fieldErrorTranslationKey(code) });
      control?.markAsTouched();
    }
    return error.translationKey;
  }

  /** Changed elsewhere: shows it as it is now, and lets the change be made again. */
  protected reload(): void {
    this.notice.set(null);
    this.loaded.reload();
  }

  protected remove(organization: PlatformTenant): void {
    this.dialog
      .open<DeleteOrganizationDialog, PlatformTenant, PlatformTenant>(DeleteOrganizationDialog, {
        data: organization,
        width: 'min(560px, 100vw)',
      })
      .afterClosed()
      .subscribe((deleting) => {
        if (!deleting) return;
        this.fill(deleting);
        this.notice.set(null);
      });
  }
}
