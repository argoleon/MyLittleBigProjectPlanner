import { Component, ElementRef, computed, input, output, resource, signal, viewChild } from '@angular/core';
import { toObservable, toSignal } from '@angular/core/rxjs-interop';
import { MatAutocompleteModule, MatAutocompleteSelectedEvent } from '@angular/material/autocomplete';
import { MatChipsModule } from '@angular/material/chips';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { TranslocoPipe } from '@jsverse/transloco';
import { debounceTime } from 'rxjs';

/** A value of a list, as it is offered or held. */
export interface PickedValue {
  readonly id: string;
  readonly label?: string | null;
  /** Gone from the source of the list: shown where it is held, offered no more. */
  readonly obsolete?: boolean | null;
}

/** Finds the values whose name holds a text, on the server. */
export type ValueSearch = (text: string) => Promise<readonly PickedValue[]>;

/** How long after the last key the server is asked. */
export const VALUE_SEARCH_MS = 250;

/**
 * Values of a list too long to be shown whole (P02-US05): those chosen as
 * chips, and a search on the server to add one; one at most unless
 * `multiple`. Holds identifiers, as the form and the API do.
 */
@Component({
  selector: 'ui-value-picker',
  imports: [MatAutocompleteModule, MatChipsModule, MatFormFieldModule, MatIconModule, TranslocoPipe],
  templateUrl: './value-picker.html',
  styleUrl: './field-input.scss',
})
export class ValuePicker {
  readonly label = input.required<string>();
  /** The identifiers chosen: a list if `multiple`, else one or null. */
  readonly value = input.required<string | readonly string[] | null>();
  readonly search = input.required<ValueSearch>();
  /** Values whose names are known already, those held among them. */
  readonly known = input<readonly PickedValue[]>([]);
  readonly multiple = input(false);
  readonly required = input(false);
  /** Translation key of the error to show, if any. */
  readonly error = input<string | null>(null);
  readonly hint = input<string | null | undefined>(null);
  readonly changed = output<string | readonly string[] | null>();
  readonly touched = output<void>();

  private readonly text = viewChild<ElementRef<HTMLInputElement>>('text');
  /** Found by a search, then chosen: their names stay known. */
  private readonly picked = signal<readonly PickedValue[]>([]);
  protected readonly query = signal('');
  /** The search is used: values load from then on. */
  protected readonly active = signal(false);
  private readonly debounced = toSignal(toObservable(this.query).pipe(debounceTime(VALUE_SEARCH_MS)), { initialValue: '' });
  protected readonly found = resource({
    params: () => (this.active() ? { text: this.debounced().trim(), search: this.search() } : undefined),
    loader: ({ params }) => params.search(params.text),
  });

  private readonly ids = computed<readonly string[]>(() => {
    const value = this.value();
    return value === null ? [] : typeof value === 'string' ? [value] : value;
  });
  protected readonly chosen = computed<readonly PickedValue[]>(() => {
    const names = [...this.known(), ...this.picked()];
    return this.ids().map((id) => names.find((v) => v.id === id) ?? { id });
  });
  /** A single choice is made: no search until it is removed. */
  protected readonly full = computed(() => !this.multiple() && this.ids().length > 0);
  protected readonly suggestions = computed(() => {
    if (!this.found.hasValue()) return [];
    return this.found.value().filter((v) => !v.obsolete && !this.ids().includes(v.id));
  });

  protected add(event: MatAutocompleteSelectedEvent): void {
    const value = event.option.value as PickedValue;
    this.picked.update((picked) => [...picked.filter((v) => v.id !== value.id), value]);
    this.changed.emit(this.multiple() ? [...this.ids(), value.id] : value.id);
    const text = this.text()?.nativeElement;
    if (text) text.value = '';
    this.query.set('');
  }

  protected remove(value: PickedValue): void {
    this.changed.emit(this.multiple() ? this.ids().filter((id) => id !== value.id) : null);
    this.touched.emit();
  }
}
