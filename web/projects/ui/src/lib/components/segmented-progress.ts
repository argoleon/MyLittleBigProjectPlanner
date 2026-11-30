import { Component, computed, input } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';

import { StatusCategory } from './status-chip';

/** One segment: a status category and how many tickets are in it. */
export interface ProgressSegment {
  readonly category: StatusCategory;
  readonly count: number;
}

/** The share done, in whole percent rounded down (100 only when all are done). */
export function donePercentOf(todo: number, inProgress: number, done: number): number {
  const total = todo + inProgress + done;
  return total === 0 ? 0 : Math.floor((done * 100) / total);
}

/**
 * How far a set of tickets is (an epic's, L09-US07): one bar, a segment
 * per status category (done, in progress, to do) as wide as its share,
 * colored with the `--app-status-*-bar` tokens. Screen readers get a
 * progress bar: the percent done and, as its text, the three counts; the
 * optional legend says the same in words.
 */
@Component({
  selector: 'ui-segmented-progress',
  imports: [TranslocoPipe],
  template: `
    <div
      class="bar"
      role="progressbar"
      aria-valuemin="0"
      aria-valuemax="100"
      [attr.aria-valuenow]="percent()"
      [attr.aria-label]="label()"
      [attr.aria-valuetext]="'segmentedProgress.text' | transloco: counts()"
    >
      @for (segment of segments(); track segment.category) {
        <span class="segment" [attr.data-category]="segment.category" [style.flex-grow]="segment.count"></span>
      }
    </div>
    @if (legend()) {
      <p class="legend" aria-hidden="true">
        <span class="key" data-category="done">{{ 'segmentedProgress.done' | transloco: counts() }}</span>
        <span class="key" data-category="progress">{{ 'segmentedProgress.inProgress' | transloco: counts() }}</span>
        <span class="key" data-category="todo">{{ 'segmentedProgress.todo' | transloco: counts() }}</span>
      </p>
    }
  `,
  styleUrl: './segmented-progress.scss',
})
export class SegmentedProgress {
  readonly todo = input.required<number>();
  readonly inProgress = input.required<number>();
  readonly done = input.required<number>();
  /** What the bar measures, e.g. "Progress of Unified authentication". */
  readonly label = input.required<string>();
  /** The counts in words under the bar. */
  readonly legend = input(false);

  protected readonly percent = computed(() => donePercentOf(this.todo(), this.inProgress(), this.done()));
  protected readonly counts = computed(() => ({
    done: this.done(),
    inProgress: this.inProgress(),
    todo: this.todo(),
    total: this.todo() + this.inProgress() + this.done(),
    percent: this.percent(),
  }));
  /** The segments with tickets, done first. */
  protected readonly segments = computed<ProgressSegment[]>(() =>
    (
      [
        { category: 'done', count: this.done() },
        { category: 'progress', count: this.inProgress() },
        { category: 'todo', count: this.todo() },
      ] as ProgressSegment[]
    ).filter((s) => s.count > 0),
  );
}
