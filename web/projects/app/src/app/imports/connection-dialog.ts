import { Component, inject, signal } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MAT_DIALOG_DATA, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  ImportConnection,
  ImportConnectionInput,
  createImportConnection,
  placeApiErrors,
  updateImportConnection,
} from 'ui';

/** What the dialog edits: nothing for a new connection. */
export interface ConnectionDialogData {
  readonly connection?: ImportConnection;
}

/**
 * Adds or changes a connection to a Jira site. The API token is write-only:
 * on change, leaving it empty keeps the stored one, unless the site or the
 * account changes. Closes with the saved connection.
 */
@Component({
  selector: 'app-connection-dialog',
  imports: [MatButtonModule, MatDialogModule, MatFormFieldModule, MatInputModule, ReactiveFormsModule, TranslocoPipe],
  templateUrl: './connection-dialog.html',
  styleUrl: './connection-dialog.scss',
})
export class ConnectionDialog {
  private readonly data = inject<ConnectionDialogData>(MAT_DIALOG_DATA);
  private readonly dialog = inject<MatDialogRef<ConnectionDialog, ImportConnection>>(MatDialogRef);
  private readonly api = inject(Api);
  private idempotencyKey = crypto.randomUUID();

  protected readonly editing = !!this.data.connection;
  protected readonly form = inject(FormBuilder).nonNullable.group({
    name: [this.data.connection?.name ?? '', [Validators.required, Validators.maxLength(100)]],
    site: [this.data.connection?.site ?? '', [Validators.required, Validators.pattern(/^\s*https?:\/\/\S+\s*$/)]],
    login: [this.data.connection?.login ?? '', [Validators.required]],
    token: ['', this.editing ? [] : [Validators.required]],
  });
  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  constructor() {
    // Another body is another creation.
    this.form.valueChanges.pipe(takeUntilDestroyed()).subscribe(() => (this.idempotencyKey = crypto.randomUUID()));
  }

  protected fieldError(field: keyof typeof this.form.controls): string {
    const control = this.form.controls[field];
    if (control.hasError('required')) return 'errors.field.required';
    if (control.hasError('pattern')) return 'errors.field.format';
    if (control.hasError('maxlength')) return 'errors.field.too_long';
    return (control.getError('api') as string | undefined) ?? 'errors.field.invalid';
  }

  protected async save(): Promise<void> {
    if (this.saving()) return;
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    this.saving.set(true);
    this.errorKey.set(null);
    const value = this.form.getRawValue();
    const body: ImportConnectionInput = {
      system: 'jira',
      name: value.name.trim(),
      site: value.site.trim(),
      login: value.login.trim(),
      ...(value.token ? { token: value.token } : {}),
    };
    try {
      const { connection } = this.data;
      this.dialog.close(
        connection
          ? await this.api.invoke(updateImportConnection, { id: connection.id, 'If-Match': `"${connection.version}"`, body })
          : await this.api.invoke(createImportConnection, { 'Idempotency-Key': this.idempotencyKey, body }),
      );
    } catch (error) {
      this.errorKey.set(placeApiErrors(error, this.form.controls));
    } finally {
      this.saving.set(false);
    }
  }
}
