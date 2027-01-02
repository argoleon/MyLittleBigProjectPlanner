import { Component, computed, inject, input } from '@angular/core';
import { FormControl, ReactiveFormsModule } from '@angular/forms';
import { Api, FieldRaw, IssueFormField, errorKeyOf, searchFieldValues } from 'ui';
import { FieldInput as SharedFieldInput, FieldValueSearch } from 'ui/field-input';

import { PeoplePicker } from './people-picker';

// Shared with the request portal: see `ui/src/lib/forms/custom-fields.ts`.
export { errorKeyOf } from 'ui';

/**
 * One custom field of the creation screen, by its kind: people and groups
 * picked among the project's members here, every other kind through the
 * shared `ui-field-input`.
 */
@Component({
  selector: 'app-field-input',
  imports: [PeoplePicker, ReactiveFormsModule, SharedFieldInput],
  styleUrl: './field-input.scss',
  template: `
    @let f = field();
    @switch (f.kind) {
      @case ('user') {
        <app-people-picker
          [formControl]="control()"
          [projectKey]="projectKey()"
          [label]="label()"
          [multiple]="f.multiple === true"
          [required]="required()"
          [error]="errorKey()"
        />
      }
      @case ('group') {
        <app-people-picker
          [formControl]="control()"
          [projectKey]="projectKey()"
          [label]="label()"
          kind="group"
          [required]="required()"
          [error]="errorKey()"
        />
      }
      @default {
        <ui-field-input [field]="f" [control]="control()" [search]="search" />
      }
    }
  `,
})
export class FieldInput {
  private readonly api = inject(Api);

  readonly field = input.required<IssueFormField>();
  readonly control = input.required<FormControl<FieldRaw>>();
  readonly projectKey = input.required<string>();

  protected readonly label = computed(() => this.field().label ?? this.field().key);
  protected readonly required = computed(() => this.field().mode === 'required');

  /** The lists too long for a form are searched in the project. */
  protected readonly search: FieldValueSearch = (fieldId, text) =>
    this.api.invoke(searchFieldValues, { key: this.projectKey(), fieldId, search: text || undefined });

  protected errorKey(): string | null {
    return errorKeyOf(this.control());
  }
}
