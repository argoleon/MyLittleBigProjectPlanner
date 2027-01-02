import { Component, computed, inject, signal } from '@angular/core';
import { takeUntilDestroyed, toSignal } from '@angular/core/rxjs-interop';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MAT_DIALOG_DATA, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { MatSelectModule } from '@angular/material/select';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  ImportConnection,
  ImportConnectionInput,
  ImportSystem,
  createImportConnection,
  placeApiErrors,
  updateImportConnection,
} from 'ui';

import { IMPORT_SYSTEMS, systemName } from './imports';

/** What the dialog edits: nothing for a new connection. */
export interface ConnectionDialogData {
  readonly connection?: ImportConnection;
}

/** What to type depends on the tool. */
const HINTS: Readonly<Record<ImportSystem, { readonly site: string; readonly token: string }>> = {
  jira: { site: 'imports.connection.siteHint', token: 'imports.connection.tokenHint' },
  openproject: { site: 'imports.connection.siteHintOpenProject', token: 'imports.connection.tokenHintOpenProject' },
};

/**
 * Adds or changes a connection to a Jira site or an OpenProject instance,
 * the tool being chosen once. The API token is write-only: on change,
 * leaving it empty keeps the stored one, unless the site or the account
 * changes. Closes with the saved connection.
 */
@Component({
  selector: 'app-connection-dialog',
  imports: [MatButtonModule, MatDialogModule, MatFormFieldModule, MatInputModule, MatSelectModule, ReactiveFormsModule, TranslocoPipe],
  templateUrl: './connection-dialog.html',
  styleUrl: './connection-dialog.scss',
})
export class ConnectionDialog {
  private readonly data = inject<ConnectionDialogData>(MAT_DIALOG_DATA);
  private readonly dialog = inject<MatDialogRef<ConnectionDialog, ImportConnection>>(MatDialogRef);
  private readonly api = inject(Api);
  private idempotencyKey = crypto.randomUUID();

  protected readonly editing = !!this.data.connection;
  protected readonly systems = IMPORT_SYSTEMS;
  protected readonly systemName = systemName;
  protected readonly form = inject(FormBuilder).nonNullable.group({
    system: [{ value: this.data.connection?.system ?? 'jira', disabled: this.editing } as { value: ImportSystem; disabled: boolean }],
    name: [this.data.connection?.name ?? '', [Validators.required, Validators.maxLength(100)]],
    site: [this.data.connection?.site ?? '', [Validators.required, Validators.pattern(/^\s*https?:\/\/\S+\s*$/)]],
    login: [this.data.connection?.login ?? '', [Validators.required]],
    token: ['', this.editing ? [] : [Validators.required]],
  });
  protected readonly system = toSignal(this.form.controls.system.valueChanges, { initialValue: this.form.controls.system.value });
  protected readonly hints = computed(() => HINTS[this.system()]);
  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  constructor() {
    // An OpenProject token is enough.
    const { system, login } = this.form.controls;
    const adapt = (chosen: ImportSystem) => (chosen === 'jira' ? login.enable() : login.disable());
    adapt(system.value);
    system.valueChanges.pipe(takeUntilDestroyed()).subscribe(adapt);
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
      system: value.system,
      name: value.name.trim(),
      site: value.site.trim(),
      ...(value.system === 'jira' ? { login: value.login.trim() } : {}),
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
