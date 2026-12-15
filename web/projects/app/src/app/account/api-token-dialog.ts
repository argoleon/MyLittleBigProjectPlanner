import { Clipboard } from '@angular/cdk/clipboard';
import { Component, inject, resource, signal } from '@angular/core';
import { FormControl, FormGroup, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatCheckboxModule } from '@angular/material/checkbox';
import { provideNativeDateAdapter } from '@angular/material/core';
import { MatDatepickerModule } from '@angular/material/datepicker';
import { MAT_DIALOG_DATA, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  ApiScope,
  ApiToken,
  ApiTokenOptions,
  CreatedApiToken,
  ErrorState,
  LocalDatePipe,
  createMyApiToken,
  createServiceAccountToken,
  errorTranslationKey,
  fieldErrorTranslationKey,
  fromLocalDate,
  getMyApiTokenOptions,
  getServiceAccountTokenOptions,
  isApiProblem,
  toLocalDate,
} from 'ui';

/** Longest token name, as the API checks it. */
export const NAME_MAX = 100;

/** The expiry the dialog proposes: 30 days ahead, within the organization's maximum. */
export const DEFAULT_LIFETIME_DAYS = 30;

/** The day `days` after the local date `from` (`YYYY-MM-DD`). */
export function addDays(from: string, days: number): string {
  const date = fromLocalDate(from);
  if (!date) return from;
  date.setDate(date.getDate() + days);
  return toLocalDate(date);
}

/** The expiry proposed by default with `options`: 30 days ahead, or the latest allowed. */
export function defaultExpiry(options: Pick<ApiTokenOptions, 'today' | 'latestExpiry'>): string {
  const proposed = addDays(options.today, DEFAULT_LIFETIME_DAYS);
  return proposed < options.latestExpiry ? proposed : options.latestExpiry;
}

/** The service account a token is created for; none: a personal token. */
export interface ApiTokenDialogData {
  readonly serviceAccount?: { readonly id: string; readonly name: string };
}

/**
 * Creates a personal API token in the current organization (mockup 10,
 * L15-US01), or a token of a service account (`data`, L15-US04): its name,
 * the scopes the member, or the service account, may hold, and its last
 * day, from today to the organization's maximum. Once created, its value is
 * shown this once, with a button to copy it. Closes with the token created,
 * or nothing when cancelled.
 */
@Component({
  selector: 'app-api-token-dialog',
  imports: [
    ErrorState,
    LocalDatePipe,
    MatButtonModule,
    MatCheckboxModule,
    MatDatepickerModule,
    MatDialogModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatProgressBarModule,
    ReactiveFormsModule,
    TranslocoPipe,
  ],
  providers: [provideNativeDateAdapter()],
  templateUrl: './api-token-dialog.html',
  styleUrl: './api-token-dialog.scss',
})
export class ApiTokenDialog {
  private readonly api = inject(Api);
  private readonly clipboard = inject(Clipboard);
  private readonly dialogRef = inject<MatDialogRef<ApiTokenDialog, ApiToken>>(MatDialogRef);
  /** The service account the token is for; `undefined`: a personal token. */
  protected readonly serviceAccount = inject<ApiTokenDialogData | null>(MAT_DIALOG_DATA, { optional: true })?.serviceAccount;
  protected readonly nameMax = NAME_MAX;

  protected readonly form = new FormGroup({
    name: new FormControl('', { nonNullable: true, validators: [Validators.required, Validators.maxLength(NAME_MAX)] }),
    expiresOn: new FormControl<Date | null>(null, [Validators.required]),
  });
  protected readonly options = resource({
    loader: async () => {
      const options = this.serviceAccount
        ? await this.api.invoke(getServiceAccountTokenOptions, { id: this.serviceAccount.id })
        : await this.api.invoke(getMyApiTokenOptions);
      if (!this.form.controls.expiresOn.value) this.form.controls.expiresOn.setValue(fromLocalDate(defaultExpiry(options)));
      return options;
    },
  });
  /** The scopes ticked. */
  protected readonly chosen = signal<ReadonlySet<ApiScope>>(new Set());
  /** No scope ticked when saving. */
  protected readonly scopesMissing = signal(false);
  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);
  /** The token created, with its value: shown once. */
  protected readonly created = signal<CreatedApiToken | null>(null);
  protected readonly copied = signal(false);

  protected minDate(options: ApiTokenOptions): Date | null {
    return fromLocalDate(options.today);
  }

  protected maxDate(options: ApiTokenOptions): Date | null {
    return fromLocalDate(options.latestExpiry);
  }

  protected toggle(scope: ApiScope, checked: boolean): void {
    this.chosen.update((current) => {
      const next = new Set(current);
      if (checked) next.add(scope);
      else next.delete(scope);
      return next;
    });
    if (checked) this.scopesMissing.set(false);
  }

  protected async save(): Promise<void> {
    for (const control of Object.values(this.form.controls)) {
      if (control.hasError('api')) control.updateValueAndValidity();
    }
    const scopes = (this.options.value()?.scopes ?? []).filter((scope) => this.chosen().has(scope));
    this.scopesMissing.set(scopes.length === 0);
    if (this.form.invalid || scopes.length === 0) {
      this.form.markAllAsTouched();
      return;
    }
    const { name, expiresOn } = this.form.getRawValue();
    if (!expiresOn) return;
    this.saving.set(true);
    this.errorKey.set(null);
    try {
      const body = { name: name.trim(), scopes, expiresOn: toLocalDate(expiresOn) };
      const created = this.serviceAccount
        ? await this.api.invoke(createServiceAccountToken, { id: this.serviceAccount.id, body })
        : await this.api.invoke(createMyApiToken, { body });
      this.created.set(created);
    } catch (error) {
      this.showError(error);
    } finally {
      this.saving.set(false);
    }
  }

  protected copy(): void {
    const created = this.created();
    if (created) this.copied.set(this.clipboard.copy(created.value));
  }

  protected done(): void {
    this.dialogRef.close(this.created()?.token);
  }

  /** Field errors on their field; anything else above the form. */
  private showError(error: unknown): void {
    if (!isApiProblem(error)) {
      this.errorKey.set(errorTranslationKey('unknown'));
      return;
    }
    let placed = false;
    for (const fieldError of error.fieldErrors) {
      if (fieldError.field === 'name' || fieldError.field === 'expiresOn') {
        const control = this.form.controls[fieldError.field];
        control.setErrors({ api: fieldErrorTranslationKey(fieldError.code) });
        control.markAsTouched();
        placed = true;
      }
    }
    if (!placed) this.errorKey.set(error.translationKey);
  }
}
