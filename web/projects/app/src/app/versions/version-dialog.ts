import { Component, inject, signal } from '@angular/core';
import { FormControl, FormGroup, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { provideNativeDateAdapter } from '@angular/material/core';
import { MatDatepickerModule } from '@angular/material/datepicker';
import { MAT_DIALOG_DATA, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  Version,
  createVersion,
  errorTranslationKey,
  fieldErrorTranslationKey,
  fromLocalDate,
  isApiProblem,
  toLocalDate,
  updateVersion,
} from 'ui';

/** Creates a version of the project, or changes this one. */
export interface VersionDialogData {
  readonly projectId: string;
  readonly version?: Version;
}

/** Longest name and description, as the API checks them. */
export const NAME_MAX = 100;
export const DESCRIPTION_MAX = 2000;

/**
 * Creates or changes a version of a project (L09-US06): its name, its
 * description and its release date, planned or, once released, actual.
 * Closes with the saved version.
 */
@Component({
  selector: 'app-version-dialog',
  imports: [MatButtonModule, MatDatepickerModule, MatDialogModule, MatFormFieldModule, MatInputModule, ReactiveFormsModule, TranslocoPipe],
  providers: [provideNativeDateAdapter()],
  styleUrl: './versions-dialogs.scss',
  templateUrl: './version-dialog.html',
})
export class VersionDialog {
  protected readonly data = inject<VersionDialogData>(MAT_DIALOG_DATA);
  private readonly api = inject(Api);
  private readonly dialogRef = inject<MatDialogRef<VersionDialog, Version>>(MatDialogRef);
  protected readonly nameMax = NAME_MAX;
  protected readonly descriptionMax = DESCRIPTION_MAX;
  protected readonly mode = this.data.version ? 'edit' : 'create';
  /** A released version keeps its date. */
  protected readonly dateRequired = this.data.version?.status === 'released' || !!this.data.version?.releasedAt;

  protected readonly form = new FormGroup({
    name: new FormControl(this.data.version?.name ?? '', { nonNullable: true, validators: [Validators.required, Validators.maxLength(NAME_MAX)] }),
    description: new FormControl(this.data.version?.description ?? '', { nonNullable: true, validators: [Validators.maxLength(DESCRIPTION_MAX)] }),
    releaseDate: new FormControl<Date | null>(fromLocalDate(this.data.version?.releaseDate), this.dateRequired ? [Validators.required] : []),
  });
  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  protected async save(): Promise<void> {
    const { name, description, releaseDate } = this.form.getRawValue();
    if (!name.trim()) this.form.controls.name.setErrors({ required: true });
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    this.saving.set(true);
    this.errorKey.set(null);
    const body = {
      name: name.trim(),
      description: description.trim() || null,
      releaseDate: releaseDate ? toLocalDate(releaseDate) : null,
    };
    const version = this.data.version;
    try {
      const saved = version
        ? await this.api.invoke(updateVersion, { id: version.id, 'If-Match': `"${version.version}"`, body })
        : await this.api.invoke(createVersion, { id: this.data.projectId, body });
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
    if (error.status === 412) {
      this.errorKey.set('versions.dialog.conflict');
      return;
    }
    let placed = false;
    for (const fieldError of error.fieldErrors) {
      const field = fieldError.field;
      if (field === 'name' || field === 'description' || field === 'releaseDate') {
        const control = this.form.controls[field];
        control.setErrors({ api: field === 'name' && fieldError.code === 'taken' ? 'errors.version.name_taken' : fieldErrorTranslationKey(fieldError.code) });
        control.markAsTouched();
        placed = true;
      }
    }
    if (!placed) this.errorKey.set(error.translationKey);
  }
}
