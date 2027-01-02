import { COMMA, ENTER, SPACE } from '@angular/cdk/keycodes';
import { Component, computed, input } from '@angular/core';
import { FormControl, ReactiveFormsModule } from '@angular/forms';
import { MatCheckboxModule } from '@angular/material/checkbox';
import { MatChipInputEvent, MatChipsModule } from '@angular/material/chips';
import { MatDatepickerModule } from '@angular/material/datepicker';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatSelectModule } from '@angular/material/select';
import { TranslocoPipe } from '@jsverse/transloco';

import { IssueFormField } from '../api/generated/models/issue-form-field';
import { IssueFormValue } from '../api/generated/models/issue-form-value';
import { FieldRaw, errorKeyOf } from './custom-fields';
import { PickedValue, ValuePicker, ValueSearch } from './value-picker';

/** Finds the values of the field `fieldId` whose name holds `text`, on the server. */
export type FieldValueSearch = (fieldId: string, text: string) => Promise<readonly PickedValue[]>;

/**
 * One custom field of a form, by its kind: text, number, checkbox, dates,
 * lists, labels, web address or ticket key. People and groups are not
 * here: the application picks them among its members (`app-field-input`).
 */
@Component({
  selector: 'ui-field-input',
  imports: [
    MatCheckboxModule,
    MatChipsModule,
    MatDatepickerModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatSelectModule,
    ReactiveFormsModule,
    TranslocoPipe,
    ValuePicker,
  ],
  templateUrl: './field-input.html',
  styleUrl: './field-input.scss',
})
export class FieldInput {
  readonly field = input.required<IssueFormField>();
  readonly control = input.required<FormControl<FieldRaw>>();
  /** Help shown under the field. */
  readonly hint = input<string | null | undefined>(null);

  /** Searches the lists too long to be shown whole. */
  readonly search = input<FieldValueSearch | null>(null);

  protected readonly separators = [ENTER, COMMA, SPACE] as const;
  protected readonly label = computed(() => this.field().label ?? this.field().key);
  protected readonly required = computed(() => this.field().mode === 'required');
  protected readonly values = computed<readonly IssueFormValue[]>(() => this.field().values ?? []);
  /** The search of this field, if its list is too long for the form. */
  protected readonly finder = computed<ValueSearch | null>(() => {
    const search = this.search();
    const { fieldId, searchable } = this.field();
    return search && searchable ? (text) => search(fieldId, text) : null;
  });
  protected readonly step = computed(() => {
    const decimals = this.field().decimals;
    return decimals == null ? 'any' : decimals === 0 ? '1' : `0.${'0'.repeat(decimals - 1)}1`;
  });

  protected errorKey(): string | null {
    return errorKeyOf(this.control());
  }

  protected list(): readonly string[] {
    const value = this.control().value;
    return Array.isArray(value) ? (value as readonly string[]) : [];
  }

  /** The children of the value chosen first, for a cascading list. */
  protected children(): readonly IssueFormValue[] {
    const [parent] = this.list();
    return this.values().find((v) => v.id === parent)?.children ?? [];
  }

  protected setCascade(level: 0 | 1, id: string | null): void {
    const [parent] = this.list();
    const value = level === 0 ? (id ? [id] : []) : parent ? (id ? [parent, id] : [parent]) : [];
    this.control().setValue(value);
    this.control().markAsDirty();
    this.control().markAsTouched();
  }

  protected pick(value: string | readonly string[] | null): void {
    this.control().setValue(value);
    this.control().markAsDirty();
  }

  protected addLabel(event: MatChipInputEvent): void {
    const label = event.value.trim();
    if (label && !this.list().includes(label)) {
      this.control().setValue([...this.list(), label]);
      this.control().markAsDirty();
    }
    event.chipInput.clear();
  }

  protected removeLabel(label: string): void {
    this.control().setValue(this.list().filter((l) => l !== label));
    this.control().markAsDirty();
    this.control().markAsTouched();
  }
}
