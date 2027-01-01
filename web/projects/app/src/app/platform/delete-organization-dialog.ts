import { Component, inject, signal } from '@angular/core';
import { AbstractControl, FormControl, ReactiveFormsModule, ValidationErrors, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MAT_DIALOG_DATA, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, PlatformTenant, deleteTenant, errorTranslationKey, isApiProblem } from 'ui';

/**
 * Deletes an organization and all its data (L18-US04): says what goes, and
 * asks to type its name. Closes with the organization, now being deleted.
 */
@Component({
  selector: 'app-delete-organization-dialog',
  imports: [MatButtonModule, MatDialogModule, MatFormFieldModule, MatInputModule, ReactiveFormsModule, TranslocoPipe],
  styleUrl: '../account/erasure-dialog.scss',
  template: `
    <h2 mat-dialog-title>{{ 'platform.delete.title' | transloco: { name: organization.name } }}</h2>
    <form (submit)="$event.preventDefault(); remove()" novalidate>
      <mat-dialog-content class="fields">
        <ul class="consequences">
          <li>{{ 'platform.delete.data' | transloco }}</li>
          <li>{{ 'platform.delete.accounts' | transloco }}</li>
          <li>{{ 'platform.delete.address' | transloco: { url: organization.url } }}</li>
          <li>{{ 'platform.delete.exports' | transloco }}</li>
        </ul>
        <p class="irreversible">{{ 'platform.delete.irreversible' | transloco }}</p>
        @if (errorKey(); as key) {
          <p class="message error" role="alert">{{ key | transloco }}</p>
        }
        <mat-form-field appearance="outline">
          <mat-label>{{ 'platform.delete.confirmation' | transloco: { name: organization.name } }}</mat-label>
          <input matInput [formControl]="confirmation" autocomplete="off" required />
          <mat-error>{{ (confirmation.hasError('mismatch') ? 'platform.delete.mismatch' : 'errors.field.required') | transloco }}</mat-error>
        </mat-form-field>
      </mat-dialog-content>
      <mat-dialog-actions align="end">
        <button matButton type="button" mat-dialog-close>{{ 'dialog.cancel' | transloco }}</button>
        <button matButton="filled" type="submit" class="confirm" [disabled]="deleting()">{{ 'platform.delete.submit' | transloco }}</button>
      </mat-dialog-actions>
    </form>
  `,
})
export class DeleteOrganizationDialog {
  protected readonly organization = inject<PlatformTenant>(MAT_DIALOG_DATA);
  private readonly api = inject(Api);
  private readonly dialogRef = inject<MatDialogRef<DeleteOrganizationDialog, PlatformTenant>>(MatDialogRef);

  protected readonly confirmation = new FormControl('', {
    nonNullable: true,
    validators: [
      Validators.required,
      (control: AbstractControl<string>): ValidationErrors | null =>
        !control.value || control.value.trim() === this.organization.name.trim() ? null : { mismatch: true },
    ],
  });
  protected readonly deleting = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  protected async remove(): Promise<void> {
    if (this.confirmation.invalid) {
      this.confirmation.markAsTouched();
      return;
    }
    if (this.deleting()) return;
    this.deleting.set(true);
    this.errorKey.set(null);
    try {
      this.dialogRef.close(
        await this.api.invoke(deleteTenant, {
          id: this.organization.id,
          // The API asks for the identifier of the organization confirmed here.
          confirm: this.organization.slug,
          'If-Match': `"${this.organization.version}"`,
        }),
      );
    } catch (error) {
      this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
    } finally {
      this.deleting.set(false);
    }
  }
}
