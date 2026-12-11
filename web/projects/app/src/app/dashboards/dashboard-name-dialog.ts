import { Component, inject, signal } from '@angular/core';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MAT_DIALOG_DATA, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { TranslocoPipe } from '@jsverse/transloco';
import { placeApiErrors } from 'ui';

import { NAME_MAX } from './dashboard-layout';

/** What the dialog asks: keys of its title and button, the name so far, and how to save it. */
export interface DashboardNameDialogData {
  readonly titleKey: string;
  readonly submitKey: string;
  readonly name: string;
  /** Saves the name; rejects with the API's problem to show. */
  readonly save: (name: string) => Promise<void>;
}

/**
 * The name of a dashboard (L14-US01), for a new one or to rename it.
 * Closes with `true` once saved.
 */
@Component({
  selector: 'app-dashboard-name-dialog',
  imports: [MatButtonModule, MatDialogModule, MatFormFieldModule, MatInputModule, ReactiveFormsModule, TranslocoPipe],
  template: `
    <h2 mat-dialog-title>{{ data.titleKey | transloco }}</h2>
    <form [formGroup]="form" (ngSubmit)="submit()" novalidate>
      <mat-dialog-content>
        @if (errorKey(); as errorKey) {
          <p class="error" role="alert">{{ errorKey | transloco }}</p>
        }
        <mat-form-field appearance="outline" class="name">
          <mat-label>{{ 'dashboards.fields.name' | transloco }}</mat-label>
          <input matInput formControlName="name" [maxlength]="nameMax" required />
          @if (form.controls.name.hasError('required')) {
            <mat-error>{{ 'errors.field.required' | transloco }}</mat-error>
          } @else if (form.controls.name.getError('api'); as key) {
            <mat-error>{{ key | transloco }}</mat-error>
          }
        </mat-form-field>
      </mat-dialog-content>
      <mat-dialog-actions align="end">
        <button matButton type="button" mat-dialog-close>{{ 'dialog.cancel' | transloco }}</button>
        <button matButton="filled" type="submit" [disabled]="saving()">{{ data.submitKey | transloco }}</button>
      </mat-dialog-actions>
    </form>
  `,
  styleUrl: './dashboard-name-dialog.scss',
})
export class DashboardNameDialog {
  protected readonly data = inject<DashboardNameDialogData>(MAT_DIALOG_DATA);
  private readonly dialogRef = inject<MatDialogRef<DashboardNameDialog, boolean>>(MatDialogRef);
  protected readonly nameMax = NAME_MAX;

  protected readonly form = inject(FormBuilder).nonNullable.group({
    name: [this.data.name, [Validators.required, Validators.maxLength(NAME_MAX)]],
  });
  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  protected async submit(): Promise<void> {
    const name = this.form.controls.name.value.trim();
    if (!name) this.form.controls.name.setValue('');
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    this.saving.set(true);
    this.errorKey.set(null);
    try {
      await this.data.save(name);
      this.dialogRef.close(true);
    } catch (error) {
      this.errorKey.set(placeApiErrors(error, this.form.controls));
    } finally {
      this.saving.set(false);
    }
  }
}
