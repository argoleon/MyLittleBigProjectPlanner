import { ScrollingModule } from '@angular/cdk/scrolling';
import { ChangeDetectionStrategy, Component, computed, input, output } from '@angular/core';
import { provideNativeDateAdapter } from '@angular/material/core';
import { MatDatepickerInputEvent, MatDatepickerModule } from '@angular/material/datepicker';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatTableModule } from '@angular/material/table';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { LocalDatePipe, fromLocalDate, toLocalDate } from 'ui';

import { GanttChart, GanttLine } from './gantt-lines';

/** A date changed in the table view: that of the line `index`. */
export interface GanttDateChange {
  readonly index: number;
  readonly field: 'start' | 'due';
  /** The new date (`YYYY-MM-DD`). */
  readonly date: string;
}

/** A predecessor of a line, as the table lists it. */
export interface GanttTablePredecessor {
  readonly key: string;
  /** The lag, in working days. */
  readonly lag: number;
  readonly violated: boolean;
}

/** A line of the table view, with its index in the chart and its predecessors. */
export interface GanttTableRow {
  readonly index: number;
  readonly line: GanttLine;
  readonly predecessors: readonly GanttTablePredecessor[];
  /** The first day it may start when a dependency is not met: the latest of those. */
  readonly earliest: string | null;
  /** Its dates as the date pickers take them: made once, so that a change detection never resets what is typed. */
  readonly startValue: Date | null;
  readonly dueValue: Date | null;
}

/** The rows of the table view of `chart`. */
export function ganttTableRows(chart: GanttChart): GanttTableRow[] {
  const before = new Map<number, { predecessors: GanttTablePredecessor[]; earliest: string | null }>();
  for (const dependency of chart.dependencies) {
    const entry = before.get(dependency.to) ?? { predecessors: [], earliest: null };
    entry.predecessors.push({ key: chart.lines[dependency.from].key, lag: dependency.lag, violated: dependency.violated });
    if (dependency.violated && dependency.earliest && (!entry.earliest || dependency.earliest > entry.earliest)) {
      entry.earliest = dependency.earliest;
    }
    before.set(dependency.to, entry);
  }
  return chart.lines.map((line, index) => ({
    index,
    line,
    predecessors: before.get(index)?.predecessors ?? [],
    earliest: before.get(index)?.earliest ?? null,
    startValue: fromLocalDate(line.start),
    dueValue: fromLocalDate(line.end),
  }));
}

/** The lag as the table shows it: "+2", "−1"; none when 0. */
export function shortLag(lag: number): string {
  if (lag === 0) return '';
  return lag > 0 ? `+${lag}` : `−${-lag}`;
}

/** The row height, which the virtual scroll counts on (see the styles). */
const ROW_HEIGHT = 64;

/**
 * The Gantt as a table (L12-US05, `?view=table`): the same lines, their
 * predecessors with their lag, the dependencies not met, and the dates
 * changed with a date picker; virtualized for thousands of lines.
 */
@Component({
  selector: 'app-gantt-table',
  imports: [
    LocalDatePipe,
    MatDatepickerModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatTableModule,
    RouterLink,
    ScrollingModule,
    TranslocoPipe,
  ],
  providers: [provideNativeDateAdapter()],
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: './gantt-table.html',
  styleUrl: './gantt-table.scss',
})
export class GanttTable {
  readonly chart = input.required<GanttChart>();
  /** A save in progress: the dates wait. */
  readonly saving = input(false);
  readonly dateChanged = output<GanttDateChange>();

  protected readonly rowHeight = ROW_HEIGHT;
  protected readonly columns = ['key', 'title', 'start', 'due', 'assignee', 'predecessors', 'violation'];
  protected readonly rows = computed(() => ganttTableRows(this.chart()));
  protected readonly shortLag = shortLag;
  protected readonly trackRow = (_: number, row: GanttTableRow) => row.line.id;

  /** Whether the dates of `line` may be changed here. */
  protected editable(line: GanttLine): boolean {
    return line.kind !== 'group' && line.editable;
  }

  /** A date picked or typed: sent when it is a date and another one. */
  protected changed(row: GanttTableRow, field: 'start' | 'due', event: MatDatepickerInputEvent<Date>): void {
    if (!event.value) return;
    const date = toLocalDate(event.value);
    if (date === (field === 'start' ? row.line.start : row.line.end)) return;
    this.dateChanged.emit({ index: row.index, field, date });
  }
}
