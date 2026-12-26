import { Component, computed, effect, input, model } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { FormControl, ReactiveFormsModule } from '@angular/forms';
import { ErrorStateMatcher } from '@angular/material/core';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { TranslocoPipe } from '@jsverse/transloco';

import { COLOR_PATTERN, PRODUCT_SEED } from '../portals/portal-appearance';

/** A color, typed as `#rrggbb` or picked; `problem` says what is wrong with it. */
@Component({
  selector: 'app-color-field',
  imports: [MatFormFieldModule, MatInputModule, ReactiveFormsModule, TranslocoPipe],
  styleUrl: './color-field.scss',
  template: `
    <mat-form-field appearance="outline" subscriptSizing="dynamic">
      <mat-label>{{ label() }}</mat-label>
      <input
        matInput
        [formControl]="control"
        [errorStateMatcher]="matcher"
        maxlength="7"
        autocomplete="off"
        spellcheck="false"
        [attr.data-color]="name()"
      />
      @if (hint(); as hint) {
        <mat-hint>{{ hint }}</mat-hint>
      }
      @if (problem(); as problem) {
        <mat-error>{{ problem }}</mat-error>
      }
    </mat-form-field>
    <input
      type="color"
      class="picker"
      [value]="picked()"
      (input)="value.set($any($event.target).value)"
      [attr.aria-label]="'themes.editor.pick' | transloco: { color: label() }"
    />
  `,
})
export class ColorField {
  readonly name = input.required<string>();
  readonly label = input.required<string>();
  readonly hint = input<string | null>(null);
  /** What is wrong, in the user's language. */
  readonly problem = input<string | null>(null);
  readonly value = model.required<string>();

  protected readonly control = new FormControl('', { nonNullable: true });
  protected readonly matcher: ErrorStateMatcher = { isErrorState: () => this.problem() !== null };
  protected readonly picked = computed(() => (COLOR_PATTERN.test(this.value()) ? this.value().toLowerCase() : PRODUCT_SEED));

  constructor() {
    this.control.valueChanges.pipe(takeUntilDestroyed()).subscribe((value) => this.value.set(value.trim()));
    effect(() => {
      const value = this.value();
      if (value !== this.control.value.trim()) this.control.setValue(value, { emitEvent: false });
    });
  }
}
