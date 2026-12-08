import { Component, inject, signal } from '@angular/core';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MAT_DIALOG_DATA, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, PortalInvitation, errorTranslationKey, fieldErrorTranslationKey, invitePortal, isApiProblem } from 'ui';

/** What the invite dialog needs. */
export interface PortalInviteDialogData {
  readonly portalId: string;
}

/**
 * Invites an email to a portal (L13-US04). Closes with the invitation
 * sent; a refusal (already pending, already accepted…) stays in the dialog.
 */
@Component({
  selector: 'app-portal-invite-dialog',
  imports: [MatButtonModule, MatDialogModule, MatFormFieldModule, MatInputModule, ReactiveFormsModule, TranslocoPipe],
  styleUrl: './portal-dialog.scss',
  template: `
    <h2 mat-dialog-title>{{ 'portalInvitations.dialog.title' | transloco }}</h2>
    <form [formGroup]="form" (ngSubmit)="send()" novalidate>
      <mat-dialog-content class="fields">
        @if (errorKey(); as key) {
          <p class="message error" role="alert">{{ key | transloco }}</p>
        }
        <mat-form-field appearance="outline">
          <mat-label>{{ 'portalInvitations.dialog.email' | transloco }}</mat-label>
          <input matInput type="email" formControlName="email" autocomplete="off" required />
          <mat-hint>{{ 'portalInvitations.dialog.hint' | transloco }}</mat-hint>
          @if (form.controls.email.getError('api'); as key) {
            <mat-error>{{ key | transloco }}</mat-error>
          } @else if (form.controls.email.hasError('required')) {
            <mat-error>{{ 'errors.field.required' | transloco }}</mat-error>
          } @else {
            <mat-error>{{ 'errors.field.email' | transloco }}</mat-error>
          }
        </mat-form-field>
      </mat-dialog-content>
      <mat-dialog-actions align="end">
        <button matButton type="button" mat-dialog-close>{{ 'dialog.cancel' | transloco }}</button>
        <button matButton="filled" type="submit" [disabled]="sending()">{{ 'portalInvitations.dialog.submit' | transloco }}</button>
      </mat-dialog-actions>
    </form>
  `,
})
export class PortalInviteDialog {
  private readonly api = inject(Api);
  private readonly data = inject<PortalInviteDialogData>(MAT_DIALOG_DATA);
  private readonly dialogRef = inject<MatDialogRef<PortalInviteDialog, PortalInvitation>>(MatDialogRef);

  protected readonly form = inject(FormBuilder).nonNullable.group({
    email: ['', [Validators.required, Validators.email]],
  });
  protected readonly sending = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  protected async send(): Promise<void> {
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    this.sending.set(true);
    this.errorKey.set(null);
    try {
      const invitation = await this.api.invoke(invitePortal, {
        id: this.data.portalId,
        body: { email: this.form.getRawValue().email.trim() },
      });
      this.dialogRef.close(invitation);
    } catch (error) {
      if (isApiProblem(error) && error.code === 'validation_failed' && error.fieldErrors.length > 0) {
        for (const field of error.fieldErrors) {
          if (field.field === 'email') {
            this.form.controls.email.setErrors({ api: fieldErrorTranslationKey(field.code) });
            this.form.controls.email.markAsTouched();
          } else {
            this.errorKey.set(fieldErrorTranslationKey(field.code));
          }
        }
      } else {
        this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
      }
    } finally {
      this.sending.set(false);
    }
  }
}
