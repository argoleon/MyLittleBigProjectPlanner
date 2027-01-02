import { Component, computed, input } from '@angular/core';
import { MatIconModule } from '@angular/material/icon';
import { TranslocoPipe } from '@jsverse/transloco';

import { IMPORT_STEPS, ImportStep } from './imports';

/**
 * Where the assistant is among its steps. Shown, not operated: an import
 * moves on by its own actions, and lives on the server between them.
 */
@Component({
  selector: 'app-import-steps',
  imports: [MatIconModule, TranslocoPipe],
  template: `
    <ol class="steps" [attr.aria-label]="'imports.steps.label' | transloco">
      @for (step of steps; track step; let i = $index) {
        <li class="step" [class.current]="i === at()" [attr.aria-current]="i === at() ? 'step' : null">
          <span class="mark" aria-hidden="true">
            @if (i < at() || done()) {
              <mat-icon class="tick">check</mat-icon>
            } @else {
              {{ i + 1 }}
            }
          </span>
          {{ 'imports.steps.' + step | transloco }}
          @if (i < at() || done()) {
            <span class="cdk-visually-hidden">{{ 'imports.steps.done' | transloco }}</span>
          }
        </li>
      }
    </ol>
  `,
  styleUrl: './import-steps.scss',
})
export class ImportSteps {
  readonly current = input.required<ImportStep>();
  /** Every step is behind. */
  readonly done = input(false);

  protected readonly steps = IMPORT_STEPS;
  protected readonly at = computed(() => IMPORT_STEPS.indexOf(this.current()));
}
