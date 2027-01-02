import { Component, inject, signal } from '@angular/core';
import { takeUntilDestroyed, toSignal } from '@angular/core/rxjs-interop';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MAT_DIALOG_DATA, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatSelectModule } from '@angular/material/select';
import { MatSlideToggleModule } from '@angular/material/slide-toggle';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  ExternalSource,
  ExternalSourceFrequency,
  ExternalSourceInput,
  ExternalSourceKind,
  ExternalSourceTestResult,
  LocalNumberPipe,
  createExternalSource,
  placeApiErrors,
  sendExternalSourceFile,
  testExternalSource,
  updateExternalSource,
} from 'ui';

import { CSV_MAX_BYTES, SOURCE_FREQUENCIES, SOURCE_KINDS, csvText, readingErrorKey, sourceReasonKey } from './sources';

/** What the dialog edits: nothing for a new source. */
export interface SourceDialogData {
  readonly source?: ExternalSource;
}

/**
 * Adds or changes a source of list values: an address that answers JSON, or
 * a CSV file. "Test" reads it without saving and shows the first values. The
 * `Authorization` value is write-only: left empty, the stored one is kept.
 * Closes with the saved source.
 */
@Component({
  selector: 'app-source-dialog',
  imports: [
    LocalNumberPipe,
    MatButtonModule,
    MatDialogModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatProgressBarModule,
    MatSelectModule,
    MatSlideToggleModule,
    ReactiveFormsModule,
    TranslocoPipe,
  ],
  templateUrl: './source-dialog.html',
  styleUrl: './source-dialog.scss',
})
export class SourceDialog {
  private readonly dialog = inject<MatDialogRef<SourceDialog, ExternalSource>>(MatDialogRef);
  private readonly api = inject(Api);
  private idempotencyKey = crypto.randomUUID();

  /** As it is stored; also set once added, if its file is then refused. */
  protected readonly source = signal(inject<SourceDialogData>(MAT_DIALOG_DATA).source);
  protected readonly kinds = SOURCE_KINDS;
  protected readonly frequencies = SOURCE_FREQUENCIES;
  protected readonly form = inject(FormBuilder).nonNullable.group({
    name: [this.source()?.name ?? '', [Validators.required, Validators.maxLength(100)]],
    kind: [(this.source()?.kind ?? 'json') as ExternalSourceKind],
    url: [this.source()?.url ?? '', [Validators.required, Validators.pattern(/^\s*https?:\/\/\S+\s*$/)]],
    itemsPath: [this.source()?.itemsPath ?? ''],
    keyField: [this.source()?.keyField ?? '', [Validators.required]],
    labelField: [this.source()?.labelField ?? '', [Validators.required]],
    frequency: [(this.source()?.frequency ?? 'daily') as ExternalSourceFrequency],
    authorization: [''],
    forget: [false],
  });
  protected readonly kind = toSignal(this.form.controls.kind.valueChanges, { initialValue: this.form.controls.kind.value });
  /** The file chosen, read. */
  protected readonly file = signal<{ readonly name: string; readonly content: string } | null>(null);
  protected readonly result = signal<ExternalSourceTestResult | null>(null);
  /** Why the source cannot be read. */
  protected readonly readingError = signal<string | null>(null);
  protected readonly errorKey = signal<string | null>(null);
  protected readonly testing = signal(false);
  protected readonly saving = signal(false);

  constructor() {
    const { kind, url, itemsPath, frequency, authorization, forget } = this.form.controls;
    if (this.source()) kind.disable();
    const adapt = (chosen: ExternalSourceKind) => {
      for (const control of [url, itemsPath, frequency, authorization, forget]) {
        if (chosen === 'json') control.enable();
        else control.disable();
      }
    };
    adapt(kind.value);
    kind.valueChanges.pipe(takeUntilDestroyed()).subscribe(adapt);
    this.form.valueChanges.pipe(takeUntilDestroyed()).subscribe(() => {
      // Another body is another creation, and the test was of something else.
      this.idempotencyKey = crypto.randomUUID();
      this.forgetTest();
    });
  }

  private forgetTest(): void {
    this.result.set(null);
    this.readingError.set(null);
  }

  protected fieldError(field: keyof typeof this.form.controls): string {
    const control = this.form.controls[field];
    if (control.hasError('required')) return 'errors.field.required';
    if (control.hasError('pattern')) return 'errors.field.format';
    if (control.hasError('maxlength')) return 'errors.field.too_long';
    return (control.getError('api') as string | undefined) ?? 'errors.field.invalid';
  }

  protected async choose(input: HTMLInputElement): Promise<void> {
    const file = input.files?.[0];
    if (!file) return;
    this.forgetTest();
    if (file.size > CSV_MAX_BYTES) {
      this.file.set(null);
      this.readingError.set(sourceReasonKey('too_long'));
    } else {
      this.file.set({ name: file.name, content: await csvText(file) });
    }
    // The same file can be chosen again once corrected.
    input.value = '';
  }

  /** What tells how to read the source; without `authorization`, the stored one is kept. */
  private reading(): Omit<ExternalSourceInput, 'name'> {
    const value = this.form.getRawValue();
    const columns = { kind: value.kind, keyField: value.keyField.trim(), labelField: value.labelField.trim() };
    if (value.kind === 'csv') return columns;
    const given = value.authorization.trim();
    return {
      ...columns,
      url: value.url.trim(),
      itemsPath: value.itemsPath.trim(),
      ...(given || value.forget ? { authorization: given } : {}),
    };
  }

  /** Reads the source as it is entered, and changes nothing. */
  protected async test(): Promise<void> {
    if (this.testing() || this.saving()) return;
    const { url, keyField, labelField } = this.form.controls;
    const isFile = this.kind() === 'csv';
    const needed = isFile ? [keyField, labelField] : [url, keyField, labelField];
    if (needed.some((control) => control.invalid)) {
      for (const control of needed) control.markAsTouched();
      return;
    }
    this.forgetTest();
    this.errorKey.set(null);
    const file = this.file();
    if (isFile && !file) {
      this.readingError.set(sourceReasonKey('required'));
      return;
    }
    this.testing.set(true);
    try {
      const source = this.source();
      const body = {
        ...this.reading(),
        ...(isFile ? { content: file?.content } : {}),
        ...(source ? { sourceId: source.id } : {}),
      };
      this.result.set(await this.api.invoke(testExternalSource, { body }));
    } catch (error) {
      this.fail(error);
    } finally {
      this.testing.set(false);
    }
  }

  protected async save(): Promise<void> {
    if (this.saving() || this.testing()) return;
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    this.saving.set(true);
    this.errorKey.set(null);
    this.readingError.set(null);
    const { name, kind, frequency } = this.form.getRawValue();
    const body: ExternalSourceInput = { name: name.trim(), ...this.reading(), ...(kind === 'json' ? { frequency } : {}) };
    try {
      const stored = this.source();
      let saved = stored
        ? await this.api.invoke(updateExternalSource, { id: stored.id, 'If-Match': `"${stored.version}"`, body })
        : await this.api.invoke(createExternalSource, { 'Idempotency-Key': this.idempotencyKey, body });
      // Its file may be refused: saving again then changes this source.
      this.source.set(saved);
      this.form.controls.kind.disable({ emitEvent: false });
      const file = this.file();
      if (kind === 'csv' && file) {
        saved = await this.api.invoke(sendExternalSourceFile, { id: saved.id, body: { content: file.content } });
      }
      this.dialog.close(saved);
    } catch (error) {
      this.fail(error);
    } finally {
      this.saving.set(false);
    }
  }

  private fail(error: unknown): void {
    const reading = readingErrorKey(error);
    if (reading) this.readingError.set(reading);
    else this.errorKey.set(placeApiErrors(error, this.form.controls));
  }
}
