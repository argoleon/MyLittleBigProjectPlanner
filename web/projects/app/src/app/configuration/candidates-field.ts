import { Component, inject, input, output, signal } from '@angular/core';
import { MatAutocompleteModule, MatAutocompleteSelectedEvent } from '@angular/material/autocomplete';
import { MatChipsModule } from '@angular/material/chips';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, GrantCandidate, HolderKind, NamedRef, listTransitionCandidates } from 'ui';

/**
 * Groups or members found by name (P02-US02), those chosen as chips:
 * several, or one that the next choice replaces.
 */
@Component({
  selector: 'app-candidates-field',
  imports: [MatAutocompleteModule, MatChipsModule, MatFormFieldModule, MatIconModule, MatInputModule, TranslocoPipe],
  template: `
    @if (chosen().length > 0) {
      <mat-chip-set [attr.aria-label]="label()">
        @for (ref of chosen(); track ref.id) {
          <mat-chip (removed)="remove(ref)">
            {{ ref.name || ('config.workflows.rules.deleted' | transloco) }}
            <button matChipRemove type="button" [attr.aria-label]="'config.workflows.rules.advanced.removeRef' | transloco: { name: ref.name }">
              <mat-icon aria-hidden="true">cancel</mat-icon>
            </button>
          </mat-chip>
        }
      </mat-chip-set>
    }
    <mat-form-field appearance="outline" subscriptSizing="dynamic">
      <mat-label>{{ label() }}</mat-label>
      <input
        #text
        matInput
        class="candidate-search"
        autocomplete="off"
        [matAutocomplete]="auto"
        (input)="search(text.value)"
        (focus)="search(text.value)"
      />
      <mat-autocomplete #auto="matAutocomplete" (optionSelected)="choose($event, text)">
        @for (option of options(); track option.id) {
          <mat-option [value]="option">{{ option.name }}@if (option.email) { · {{ option.email }}}</mat-option>
        }
      </mat-autocomplete>
    </mat-form-field>
  `,
  styleUrl: './candidates-field.scss',
})
export class CandidatesField {
  private readonly api = inject(Api);

  readonly kind = input.required<HolderKind>();
  readonly label = input.required<string>();
  readonly chosen = input.required<readonly NamedRef[]>();
  /** Several can be chosen; otherwise a choice replaces the last one. */
  readonly multiple = input(false);
  readonly changed = output<NamedRef[]>();

  protected readonly options = signal<GrantCandidate[]>([]);
  private searches = 0;

  protected async search(text: string): Promise<void> {
    const search = ++this.searches;
    const found = await this.api.invoke(listTransitionCandidates, { search: text.trim() || undefined, limit: 10 });
    if (search === this.searches) this.options.set(found.filter((c) => c.kind === this.kind()));
  }

  protected choose(event: MatAutocompleteSelectedEvent, text: HTMLInputElement): void {
    const { id, name } = event.option.value as GrantCandidate;
    text.value = '';
    this.options.set([]);
    const others = this.multiple() ? this.chosen().filter((r) => r.id !== id) : [];
    this.changed.emit([...others, { id, name }]);
  }

  protected remove(ref: NamedRef): void {
    this.changed.emit(this.chosen().filter((r) => r.id !== ref.id));
  }
}
