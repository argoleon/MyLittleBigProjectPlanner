import { Component, computed, inject, signal } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { FormControl, FormGroup, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MAT_DIALOG_DATA, MatDialog, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatSelectModule } from '@angular/material/select';
import { MatSlideToggleModule } from '@angular/material/slide-toggle';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  ConfirmDialog,
  ConfirmDialogData,
  RequestType,
  RequestTypeOption,
  RequestTypeOptions,
  TranslatableInput,
  TranslationsForm,
  createRequestType,
  deleteRequestType,
  errorTranslationKey,
  isApiProblem,
  translationsForm,
  translationsValue,
  updateRequestType,
  IconPipe,
} from 'ui';

import { placeApiErrors } from '../configuration/form-errors';
import {
  DESCRIPTION_MAX,
  FIELD_LABEL_MAX,
  FieldRowValue,
  HELP_MAX,
  ICONS,
  MAX_FIELDS,
  NAME_MAX,
  addable,
  fieldsBody,
  newRow,
  refKey,
  rowsFor,
} from './request-types';

/** What the editor of a request type is opened with. */
export interface RequestTypeDialogData {
  readonly portalId: string;
  /** The request type to change; null to add one. */
  readonly requestType: RequestType | null;
  readonly options: RequestTypeOptions;
}

/** How the editor closed: a request type saved, or removed. */
export type RequestTypeDialogResult = { readonly saved: RequestType } | { readonly removed: RequestType };

/** A field of the form being edited: what it is, and its controls. */
interface FieldRow {
  readonly value: FieldRowValue;
  readonly required: FormControl<boolean>;
  readonly label: TranslationsForm;
  readonly help: TranslationsForm;
}

function fieldRow(value: FieldRowValue): FieldRow {
  const required = new FormControl(value.required, { nonNullable: true });
  if (value.locked) required.disable();
  return {
    value,
    required,
    label: translationsForm(value.labelTranslations, { maxLength: FIELD_LABEL_MAX, required: false }),
    help: translationsForm(value.helpTranslations, { maxLength: HELP_MAX, required: false }),
  };
}

/**
 * Adds or changes a request type of a portal (mockup 23, L13-US02): its
 * name and description in French and English, its icon, the issue type of
 * its tickets, and its form: the fields the project's configuration
 * offers for that type, in order, each optional or required, with its own
 * label and help text if wanted. The fields the configuration requires
 * stay on the form, required.
 */
@Component({
  selector: 'app-request-type-dialog',
  imports: [IconPipe, MatButtonModule, MatDialogModule, MatFormFieldModule, MatIconModule, MatSelectModule, MatSlideToggleModule, ReactiveFormsModule, TranslatableInput, TranslocoPipe],
  styleUrl: './request-type-dialog.scss',
  templateUrl: './request-type-dialog.html',
})
export class RequestTypeDialog {
  protected readonly data = inject<RequestTypeDialogData>(MAT_DIALOG_DATA);
  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);
  private readonly dialogRef = inject<MatDialogRef<RequestTypeDialog, RequestTypeDialogResult>>(MatDialogRef);
  private readonly idempotencyKey = crypto.randomUUID();

  protected readonly icons = ICONS;
  protected readonly nameMax = NAME_MAX;
  protected readonly descriptionMax = DESCRIPTION_MAX;
  protected readonly labelMax = FIELD_LABEL_MAX;
  protected readonly helpMax = HELP_MAX;
  protected readonly maxFields = MAX_FIELDS;
  protected readonly issueTypes = this.data.options.issueTypes;

  protected readonly form = new FormGroup({
    nameTranslations: translationsForm(this.data.requestType?.nameTranslations ?? {}, { maxLength: NAME_MAX }),
    descriptionTranslations: translationsForm(this.data.requestType?.descriptionTranslations ?? {}, { maxLength: DESCRIPTION_MAX, required: false }),
    icon: new FormControl(this.data.requestType?.icon ?? ICONS[0], { nonNullable: true, validators: [Validators.required] }),
    issueTypeId: new FormControl(this.initialType(), { nonNullable: true, validators: [Validators.required] }),
  });

  private readonly issueTypeId = signal(this.form.controls.issueTypeId.value);
  protected readonly option = computed<RequestTypeOption | null>(() => this.issueTypes.find((t) => t.id === this.issueTypeId()) ?? null);
  protected readonly rows = signal<readonly FieldRow[]>(this.initialRows());
  /** The fields the configuration offers that the form lacks. */
  protected readonly addable = computed(() =>
    addable(
      this.option(),
      this.rows().map((r) => r.value),
    ),
  );
  /** Fields set before that the configuration no longer offers: they go. */
  protected readonly droppedCount = (this.data.requestType?.fields ?? []).filter((f) => f.dropped).length;
  /** The row whose label and help are shown, by key. */
  protected readonly customizing = signal<string | null>(null);
  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  constructor() {
    this.form.controls.issueTypeId.valueChanges.pipe(takeUntilDestroyed()).subscribe((id) => {
      this.issueTypeId.set(id);
      const option = this.option();
      // The fields the new type still offers stay, with how they were set.
      if (option) this.rows.set(rowsFor(option, this.rows().map((r) => this.valueOf(r))).map(fieldRow));
    });
  }

  protected iconOf(id: string): string {
    return this.issueTypes.find((t) => t.id === id)?.icon ?? 'help';
  }

  protected add(key: string): void {
    const offer = this.addable().find((o) => refKey(o) === key);
    if (offer) this.rows.update((rows) => [...rows, fieldRow(newRow(offer))]);
  }

  protected remove(row: FieldRow): void {
    this.rows.update((rows) => rows.filter((r) => r !== row));
  }

  protected move(index: number, by: number): void {
    const to = index + by;
    this.rows.update((rows) => {
      if (to < 0 || to >= rows.length) return rows;
      const moved = [...rows];
      [moved[index], moved[to]] = [moved[to], moved[index]];
      return moved;
    });
  }

  protected toggleCustomize(row: FieldRow): void {
    this.customizing.update((key) => (key === row.value.key ? null : row.value.key));
  }

  protected async save(): Promise<void> {
    const rowsValid = this.rows().every((r) => r.label.valid && r.help.valid);
    if (this.form.invalid || !rowsValid) {
      this.form.markAllAsTouched();
      for (const row of this.rows()) {
        row.label.markAllAsTouched();
        row.help.markAllAsTouched();
      }
      return;
    }
    this.saving.set(true);
    this.errorKey.set(null);
    const value = this.form.getRawValue();
    const body = {
      nameTranslations: translationsValue(this.form.controls.nameTranslations),
      descriptionTranslations: translationsValue(this.form.controls.descriptionTranslations),
      icon: value.icon,
      issueTypeId: value.issueTypeId,
      fields: fieldsBody(this.rows().map((r) => this.valueOf(r))),
    };
    const current = this.data.requestType;
    try {
      const saved = current
        ? await this.api.invoke(updateRequestType, { id: this.data.portalId, requestTypeId: current.id, 'If-Match': `"${current.version}"`, body })
        : await this.api.invoke(createRequestType, { id: this.data.portalId, 'Idempotency-Key': this.idempotencyKey, body });
      this.dialogRef.close({ saved });
    } catch (error) {
      this.errorKey.set(placeApiErrors(error, this.form.controls));
    } finally {
      this.saving.set(false);
    }
  }

  protected removeRequestType(requestType: RequestType): void {
    this.dialog
      .open<ConfirmDialog, ConfirmDialogData, boolean>(ConfirmDialog, {
        data: {
          titleKey: 'portals.requestTypes.removeTitle',
          messageKey: 'portals.requestTypes.removeMessage',
          confirmKey: 'portals.requestTypes.remove',
          params: { name: requestType.name ?? '' },
        },
        width: 'min(480px, 100vw)',
      })
      .afterClosed()
      .subscribe((confirmed) => {
        if (confirmed) void this.confirmRemove(requestType);
      });
  }

  private async confirmRemove(requestType: RequestType): Promise<void> {
    this.saving.set(true);
    this.errorKey.set(null);
    try {
      await this.api.invoke(deleteRequestType, { id: this.data.portalId, requestTypeId: requestType.id, 'If-Match': `"${requestType.version}"` });
      this.dialogRef.close({ removed: requestType });
    } catch (error) {
      this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
    } finally {
      this.saving.set(false);
    }
  }

  private valueOf(row: FieldRow): FieldRowValue {
    return {
      ...row.value,
      required: row.value.locked || row.required.value,
      labelTranslations: translationsValue(row.label),
      helpTranslations: translationsValue(row.help),
    };
  }

  /** The request type's issue type, else the first one a form can use. */
  private initialType(): string {
    return this.data.requestType?.issueTypeId ?? this.data.options.issueTypes.find((t) => t.offerable)?.id ?? '';
  }

  private initialRows(): FieldRow[] {
    const option = this.data.options.issueTypes.find((t) => t.id === this.initialType());
    if (!option) return [];
    return rowsFor(option, this.data.requestType?.fields).map(fieldRow);
  }
}
