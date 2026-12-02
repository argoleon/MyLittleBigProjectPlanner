import { Component, computed, input } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';
import { LocalDatePipe, RecurringSeries } from 'ui';

import { summaryOf, weekdayDate } from './series-model';

/**
 * How a series repeats, as a sentence: "Every week on Monday, Thursday",
 * "Every month on the last Friday"; days named in the user's locale. One
 * text, spaces kept, so that it reads as a sentence.
 */
@Component({
  selector: 'app-series-sentence',
  imports: [LocalDatePipe, TranslocoPipe],
  template: `
    @let how = sentence();
    <span class="every">{{ how.textKey | transloco: { n: how.n, day: how.day, week: how.week ? (how.week | transloco) : '' } }}</span>
    @if (how.weekdays.length > 0) {
      {{ ' ' }}<span class="weekdays"
        >@for (day of how.weekdays; track day; let last = $last) {{{ (weekdayDate(day) | localDate: { weekday: 'long' }) + (last ? '' : ', ') }}}</span
      >
    }
  `,
})
export class SeriesSentence {
  readonly series = input.required<RecurringSeries>();

  protected readonly sentence = computed(() => summaryOf(this.series()));
  protected readonly weekdayDate = weekdayDate;
}
