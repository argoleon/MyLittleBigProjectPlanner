import { Component, inject, signal } from '@angular/core';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MAT_DIALOG_DATA, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { MatSelectModule } from '@angular/material/select';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  ServiceAccount,
  TenantRole,
  createServiceAccount,
  errorTranslationKey,
  fieldErrorTranslationKey,
  isApiProblem,
  updateServiceAccount,
} from 'ui';

import { TENANT_ROLES } from './invite-dialog';

/** Longest name and description, as the API checks them. */
export const SERVICE_ACCOUNT_NAME_MAX = 100;
export const SERVICE_ACCOUNT_DESCRIPTION_MAX = 500;

/**
 * Creates a service account, or changes one (`data`): its name, its
 * description and its tenant role, chosen like a member's (L15-US04).
 * Closes with the service account saved.
 */
@Component({
  selector: 'app-service-account-dialog',
  imports: [
    MatButtonModule,
    MatDialogModule,
    MatFormFieldModule,
    MatInputModule,
    MatSelectModule,
    ReactiveFormsModule,
    TranslocoPipe,
  ],
  styleUrl: './service-account-dialog.scss',
  template: `
    <h2 mat-dialog-title>
      {{ (account ? 'admin.serviceAccounts.editTitle' : 'admin.serviceAccounts.createTitle') | transloco }}
    </h2>
    <form [formGroup]="form" (ngSubmit)="save()" novalidate>
      <mat-dialog-content class="fields">
        @if (!account) {
          <p class="intro">{{ 'admin.serviceAccounts.createIntro' | transloco }}</p>
        }
        @if (errorKey(); as key) {
          <p class="message error" role="alert">{{ key | transloco }}</p>
        }
        <mat-form-field appearance="outline">
          <mat-label>{{ 'admin.serviceAccounts.name' | transloco }}</mat-label>
          <input matInput formControlName="name" autocomplete="off" required [maxlength]="nameMax" />
          <mat-hint>{{ 'admin.serviceAccounts.nameHint' | transloco }}</mat-hint>
          <mat-error>
            {{ form.controls.name.getError('api') ?? 'errors.field.required' | transloco }}
          </mat-error>
        </mat-form-field>
        <mat-form-field appearance="outline">
          <mat-label>{{ 'admin.serviceAccounts.description' | transloco }}</mat-label>
          <textarea matInput formControlName="description" rows="3" [maxlength]="descriptionMax"></textarea>
          @if (form.controls.description.getError('api'); as key) {
            <mat-error>{{ key | transloco }}</mat-error>
          }
        </mat-form-field>
        <mat-form-field appearance="outline">
          <mat-label>{{ 'admin.serviceAccounts.role' | transloco }}</mat-label>
          <mat-select formControlName="tenantRole">
            @for (role of roles; track role) {
              <mat-option [value]="role">{{ 'shell.role.' + role | transloco }}</mat-option>
            }
          </mat-select>
          <mat-hint>{{ 'admin.serviceAccounts.roleHint' | transloco }}</mat-hint>
        </mat-form-field>
      </mat-dialog-content>
      <mat-dialog-actions align="end">
        <button matButton type="button" mat-dialog-close>{{ 'dialog.cancel' | transloco }}</button>
        <button matButton="filled" type="submit" class="submit" [disabled]="saving()">
          {{ (account ? 'admin.serviceAccounts.save' : 'admin.serviceAccounts.create') | transloco }}
        </button>
      </mat-dialog-actions>
    </form>
  `,
})
export class ServiceAccountDialog {
  protected readonly account = inject<ServiceAccount | undefined>(MAT_DIALOG_DATA);
  private readonly api = inject(Api);
  private readonly dialogRef = inject<MatDialogRef<ServiceAccountDialog, ServiceAccount>>(MatDialogRef);

  protected readonly roles = TENANT_ROLES;
  protected readonly nameMax = SERVICE_ACCOUNT_NAME_MAX;
  protected readonly descriptionMax = SERVICE_ACCOUNT_DESCRIPTION_MAX;
  protected readonly form = inject(FormBuilder).nonNullable.group({
    name: [this.account?.name ?? '', Validators.required],
    description: [this.account?.description ?? ''],
    tenantRole: [(this.account?.tenantRole ?? 'member') as TenantRole],
  });
  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);
  private readonly idempotencyKey = crypto.randomUUID();

  protected async save(): Promise<void> {
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    this.saving.set(true);
    this.errorKey.set(null);
    const { name, description, tenantRole } = this.form.getRawValue();
    const fields = { name: name.trim(), description: description.trim() || null, tenantRole };
    try {
      const saved = this.account
        ? await this.api.invoke(updateServiceAccount, {
            id: this.account.id,
            'If-Match': `"${this.account.version}"`,
            body: { ...fields, disabled: this.account.disabled },
          })
        : await this.api.invoke(createServiceAccount, { 'Idempotency-Key': this.idempotencyKey, body: fields });
      this.dialogRef.close(saved);
    } catch (error) {
      this.showError(error);
    } finally {
      this.saving.set(false);
    }
  }

  /** Field errors on their field; anything else above the form. */
  private showError(error: unknown): void {
    if (!isApiProblem(error)) {
      this.errorKey.set(errorTranslationKey('unknown'));
      return;
    }
    let placed = false;
    for (const fieldError of error.fieldErrors) {
      if (fieldError.field === 'name' || fieldError.field === 'description') {
        const control = this.form.controls[fieldError.field];
        control.setErrors({ api: fieldErrorTranslationKey(fieldError.code) });
        control.markAsTouched();
        placed = true;
      }
    }
    if (!placed) this.errorKey.set(error.translationKey);
  }
}
