import { Component, computed, inject, input, output } from '@angular/core';
import { Api, listExternalSourceValues } from 'ui';
import { PickedValue, ValuePicker, ValueSearch } from 'ui/field-input';

import { SourceNames } from './source-names';

/** Values of an external source picked in a configuration (P02-US05): a condition, or what a rule sets. */
@Component({
  selector: 'app-source-values-field',
  imports: [ValuePicker],
  template: `
    <ui-value-picker
      [label]="label()"
      [value]="held()"
      [known]="known()"
      [search]="search()"
      [multiple]="multiple()"
      (changed)="changed.emit($event)"
      (touched)="touched.emit()"
    />
  `,
})
export class SourceValuesField {
  private readonly api = inject(Api);
  private readonly names = inject(SourceNames);

  readonly sourceId = input.required<string>();
  readonly label = input.required<string>();
  /** The identifiers held, as the form has them. */
  readonly value = input.required<unknown>();
  readonly multiple = input(false);
  readonly changed = output<string | readonly string[] | null>();
  readonly touched = output<void>();

  protected readonly held = computed<string | readonly string[] | null>(() => {
    const value = this.value();
    if (Array.isArray(value)) return value as string[];
    return typeof value === 'string' && value !== '' ? value : null;
  });
  protected readonly search = computed<ValueSearch>(() => {
    const id = this.sourceId();
    return async (text) => {
      const found = await this.api.invoke(listExternalSourceValues, { id, search: text || undefined });
      this.names.remember(found);
      return found;
    };
  });
  /** Those held, by name as soon as it is read. */
  protected readonly known = computed<PickedValue[]>(() =>
    [this.held() ?? []].flat().flatMap((id) => this.names.valueOf(this.sourceId(), id) ?? []),
  );
}
