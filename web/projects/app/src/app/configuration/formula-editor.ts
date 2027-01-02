import { Component, inject, input, signal, viewChild } from '@angular/core';
import { FormControl, ReactiveFormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import { Api, ConfigField, FormulaPreview, FormulaPreviewRequest, LocaleService, previewFormula, resolveLabel } from 'ui';

import { CalculatedValue } from '../issues/calculated-value';
import { QueryEditor } from '../search/query-editor';
import { placeApiErrors } from './form-errors';
import { FormulaMessage, formulaMessage, suggestFormula } from './formulas';

/**
 * The formula of a calculated field (P02-US04): the fields and functions
 * completed as it is written, and tried on a ticket before the field is
 * saved. A refused formula says why and selects the part concerned.
 */
@Component({
  selector: 'app-formula-editor',
  imports: [CalculatedValue, MatButtonModule, MatFormFieldModule, MatInputModule, QueryEditor, ReactiveFormsModule, TranslocoPipe],
  templateUrl: './formula-editor.html',
  styleUrl: './formula-editor.scss',
})
export class FormulaEditor {
  private readonly api = inject(Api);
  private readonly locale = inject(LocaleService);
  private readonly transloco = inject(TranslocoService);
  private readonly editor = viewChild.required(QueryEditor);

  readonly configId = input.required<string>();
  readonly control = input.required<FormControl<string>>();
  /** The fields the formula may read. */
  readonly fields = input.required<readonly ConfigField[]>();
  /** The field being edited, its formula among its options. */
  readonly request = input.required<FormulaPreviewRequest>();

  protected readonly issue = new FormControl('', { nonNullable: true });
  protected readonly running = signal(false);
  protected readonly message = signal<FormulaMessage | null>(null);
  protected readonly errorKey = signal<string | null>(null);
  protected readonly result = signal<FormulaPreview | null>(null);
  /** An answer about an older formula is dropped. */
  private asked = 0;

  protected readonly suggest = (formula: string, caret: number) =>
    Promise.resolve(
      suggestFormula(formula, caret, this.fields(), {
        label: (field) => resolveLabel(field.labelTranslations, this.locale.language()) || field.key,
        t: (key) => this.transloco.translate(key),
      }),
    );

  protected changed(formula: string): void {
    if (formula === this.control().value) return;
    this.control().setValue(formula);
    this.control().markAsDirty();
    this.clear();
  }

  private clear(): void {
    this.asked++;
    this.running.set(false);
    this.message.set(null);
    this.errorKey.set(null);
    this.result.set(null);
  }

  /** Checks the formula, and says what it gives on the ticket if one is named. */
  async run(): Promise<void> {
    this.clear();
    this.issue.setErrors(null);
    const asked = this.asked;
    const formula = this.control().value;
    const issue = this.issue.value.trim().toUpperCase();
    this.running.set(true);
    try {
      const body = { ...this.request(), ...(issue ? { issue } : {}) };
      const tried = await this.api.invoke(previewFormula, { id: this.configId(), body });
      if (asked !== this.asked) return;
      if (tried.problem) {
        const message = formulaMessage(formula, tried.problem);
        this.message.set(message);
        this.editor().focusRange(message.start, message.end);
      } else {
        this.result.set(tried);
      }
    } catch (error) {
      if (asked === this.asked) this.errorKey.set(placeApiErrors(error, { issue: this.issue }));
    } finally {
      if (asked === this.asked) this.running.set(false);
    }
  }
}
