import { Component, inject, signal } from '@angular/core';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatCheckboxModule } from '@angular/material/checkbox';
import { MAT_DIALOG_DATA, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, PlatformAccount, eraseAccount, errorTranslationKey, isApiProblem } from 'ui';

import { emailConfirmation } from '../account/erasure-dialog';

/**
 * Erases a global account for a platform super admin (right to erasure,
 * §14, L18-US04): says what is anonymized and what stays, and asks to type
 * the account's email. Closes with `true` once erased.
 */
@Component({
  selector: 'app-erase-account-dialog',
  imports: [MatButtonModule, MatCheckboxModule, MatDialogModule, MatFormFieldModule, MatInputModule, ReactiveFormsModule, TranslocoPipe],
  styleUrl: '../account/erasure-dialog.scss',
  template: `
    <h2 mat-dialog-title>{{ 'platform.erase.title' | transloco: { name: account.displayName } }}</h2>
    <form [formGroup]="form" (ngSubmit)="erase()" novalidate>
      <mat-dialog-content class="fields">
        <p>{{ 'platform.erase.intro' | transloco }}</p>
        <ul class="consequences">
          <li>{{ 'platform.erase.removed' | transloco }}</li>
          <li>{{ 'platform.erase.pseudonym' | transloco }}</li>
          <li>{{ 'platform.erase.kept' | transloco }}</li>
          <li>{{ 'platform.erase.signedOut' | transloco }}</li>
        </ul>
        <p class="irreversible">{{ 'account.erasure.irreversible' | transloco }}</p>
        @if (errorKey(); as key) {
          <p class="message error" role="alert">{{ key | transloco }}</p>
        }
        <mat-form-field appearance="outline">
          <mat-label>{{ 'account.erasure.confirmation' | transloco: { email: account.email } }}</mat-label>
          <input matInput formControlName="confirmation" autocomplete="off" required />
          <mat-error>
            {{ (form.controls.confirmation.hasError('mismatch') ? 'platform.erase.mismatch' : 'errors.field.required') | transloco }}
          </mat-error>
        </mat-form-field>
        <mat-checkbox formControlName="purgeComments">{{ 'platform.erase.purgeComments' | transloco }}</mat-checkbox>
      </mat-dialog-content>
      <mat-dialog-actions align="end">
        <button matButton type="button" mat-dialog-close>{{ 'dialog.cancel' | transloco }}</button>
        <button matButton="filled" type="submit" class="confirm" [disabled]="erasing()">{{ 'platform.erase.submit' | transloco }}</button>
      </mat-dialog-actions>
    </form>
  `,
})
export class EraseAccountDialog {
  protected readonly account = inject<PlatformAccount>(MAT_DIALOG_DATA);
  private readonly api = inject(Api);
  private readonly dialogRef = inject<MatDialogRef<EraseAccountDialog, boolean>>(MatDialogRef);

  protected readonly form = inject(FormBuilder).nonNullable.group({
    confirmation: ['', [Validators.required, emailConfirmation(this.account.email)]],
    purgeComments: [false],
  });
  protected readonly erasing = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  protected async erase(): Promise<void> {
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    if (this.erasing()) return;
    this.erasing.set(true);
    this.errorKey.set(null);
    try {
      await this.api.invoke(eraseAccount, {
        accountId: this.account.id,
        body: { purgeComments: this.form.getRawValue().purgeComments },
      });
      this.dialogRef.close(true);
    } catch (error) {
      this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
    } finally {
      this.erasing.set(false);
    }
  }
}
