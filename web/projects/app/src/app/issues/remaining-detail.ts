import { Component, ElementRef, Injector, afterNextRender, inject, input, output, signal, viewChild } from '@angular/core';
import { FormControl, FormGroup, ReactiveFormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, DurationPipe, Issue, errorTranslationKey, fieldErrorTranslationKey, isApiProblem, setIssueRemainingWork } from 'ui';

import { durationText, remainingError } from '../time/time-entry-dialog';

/**
 * The remaining work of a ticket in its details (L10-US02): shown as a
 * duration, re-estimated in place by those who may (`log_time` or `edit`):
 * typed as `7h`, `1.5`, `90m`…, saved with Enter or the check button,
 * cancelled with Escape; empty clears it. Emits `saved` once set.
 */
@Component({
  selector: 'app-remaining-detail',
  imports: [DurationPipe, MatButtonModule, MatFormFieldModule, MatIconModule, MatInputModule, ReactiveFormsModule, TranslocoPipe],
  templateUrl: './remaining-detail.html',
  styleUrl: './remaining-detail.scss',
})
export class RemainingDetail {
  private readonly api = inject(Api);
  private readonly injector = inject(Injector);

  readonly issue = input.required<Issue>();
  /** In minutes; `null`: not estimated. */
  readonly remainingMinutes = input<number | null>(null);
  readonly canEstimate = input(false);
  /** The remaining work was set. */
  readonly saved = output<void>();

  protected readonly editing = signal(false);
  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);
  protected readonly value = new FormControl('', { nonNullable: true });
  protected readonly form = new FormGroup({ value: this.value });
  private readonly field = viewChild<ElementRef<HTMLInputElement>>('field');
  private readonly editButton = viewChild<ElementRef<HTMLButtonElement>>('editButton');

  protected edit(): void {
    const minutes = this.remainingMinutes();
    this.value.setValue(minutes === null ? '' : durationText(minutes));
    this.errorKey.set(null);
    this.editing.set(true);
    this.afterRender(() => this.field()?.nativeElement.select());
  }

  protected cancel(): void {
    this.editing.set(false);
    this.errorKey.set(null);
    this.afterRender(() => this.editButton()?.nativeElement.focus());
  }

  /** Runs `action` once the view shows the change; never once destroyed. */
  private afterRender(action: () => void): void {
    afterNextRender(action, { injector: this.injector });
  }

  protected async save(): Promise<void> {
    const typed = this.value.value.trim();
    const refused = remainingError(typed);
    if (refused) {
      this.errorKey.set(refused === 'invalid' ? 'time.dialog.durationInvalid' : 'errors.field.out_of_range');
      return;
    }
    this.saving.set(true);
    this.errorKey.set(null);
    try {
      await this.api.invoke(setIssueRemainingWork, { idOrKey: this.issue().id, body: { remaining: typed } });
      this.editing.set(false);
      this.saved.emit();
      this.afterRender(() => this.editButton()?.nativeElement.focus());
    } catch (error) {
      if (!isApiProblem(error)) this.errorKey.set(errorTranslationKey('unknown'));
      else {
        const field = error.fieldErrors[0];
        this.errorKey.set(field ? fieldErrorTranslationKey(field.code) : error.translationKey);
      }
    } finally {
      this.saving.set(false);
    }
  }
}
