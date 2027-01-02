import { Component, input } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';
import { FieldKind, LocalDatePipe, LocalNumberPipe } from 'ui';

/** The value of a calculated field (P02-US04), as it reads: a number, a date, yes or no, a text, or nothing. */
@Component({
  selector: 'app-calculated-value',
  imports: [LocalDatePipe, LocalNumberPipe, TranslocoPipe],
  template: `
    @if (value() === null || value() === undefined) {
      {{ 'config.fields.formula.empty' | transloco }}
    } @else {
      @switch (kind()) {
        @case ('number') {
          {{ asNumber() | localNumber }}
        }
        @case ('date') {
          {{ asText() | localDate }}
        }
        @case ('checkbox') {
          {{ (value() === true ? 'issue.page.yes' : 'issue.page.no') | transloco }}
        }
        @default {
          {{ asText() }}
        }
      }
    }
  `,
})
export class CalculatedValue {
  readonly kind = input.required<FieldKind>();
  /** As the API gives it. */
  readonly value = input.required<unknown>();

  protected asNumber(): number {
    return Number(this.value());
  }

  protected asText(): string {
    return String(this.value());
  }
}
