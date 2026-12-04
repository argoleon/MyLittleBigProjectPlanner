import { Component, computed, inject, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatButtonToggleModule } from '@angular/material/button-toggle';
import { MAT_DIALOG_DATA, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatRadioModule } from '@angular/material/radio';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import {
  Api,
  LocalDatePipe,
  LocaleService,
  OverloadDay,
  RescheduleShift,
  isApiProblem,
  previewIssueReschedule,
} from 'ui';

import { overloadDaysText } from '../issues/overload-text';
import { NewDates } from './gantt-lines';

/** The ticket dropped at other dates, with assignments a move may take along. */
export interface RescheduleDialogData {
  readonly id: string;
  readonly key: string;
  readonly from: NewDates;
  readonly to: NewDates;
  readonly assignmentCount: number;
}

/** What the member chose: how the assignments follow, and whether an overload is forced. */
export interface RescheduleChoice {
  readonly shift: RescheduleShift;
  readonly force: boolean;
}

/** How the assignments may follow. */
type Unit = Exclude<RescheduleShift, 'none'>;

/**
 * Asked when a ticket with assignments is moved on the Gantt (L12-US03),
 * before anything is saved: its dates only, its assignments staying, or
 * its dates and its assignments, moved by the same offset in calendar
 * days (the same weekdays) or in each resource's working days. The
 * preview shows how each assignment would move and the days it would
 * overload, by resource: in blocking mode the move is refused unless the
 * member may force it (traced). Members who cannot assign resources move
 * the dates only. Closes with the choice; cancelled, nothing is saved.
 */
@Component({
  selector: 'app-reschedule-dialog',
  imports: [
    LocalDatePipe,
    MatButtonModule,
    MatButtonToggleModule,
    MatDialogModule,
    MatIconModule,
    MatProgressBarModule,
    MatRadioModule,
    TranslocoPipe,
  ],
  templateUrl: './reschedule-dialog.html',
  styleUrl: './reschedule-dialog.scss',
})
export class RescheduleDialog {
  protected readonly data = inject<RescheduleDialogData>(MAT_DIALOG_DATA);
  private readonly api = inject(Api);
  private readonly dialogRef = inject<MatDialogRef<RescheduleDialog, RescheduleChoice>>(MatDialogRef);
  private readonly locale = inject(LocaleService);
  private readonly transloco = inject(TranslocoService);
  /** How the dates read: `Nov 9`. */
  protected readonly short = { day: 'numeric', month: 'short' } as const;

  /** Dates only, or with the assignments. */
  protected readonly choice = signal<'dates' | 'shift'>('shift');
  protected readonly unit = signal<Unit>('calendar_days');
  private readonly asked = computed<RescheduleShift>(() => (this.choice() === 'dates' ? 'none' : this.unit()));

  protected readonly preview = resource({
    params: () => ({ shift: this.asked() }),
    loader: async ({ params }) => {
      const body = { startDate: this.data.to.startDate, dueDate: this.data.to.dueDate };
      try {
        return await this.api.invoke(previewIssueReschedule, { idOrKey: this.data.id, body: { ...body, shift: params.shift } });
      } catch (error) {
        // Not allowed to assign resources: the dates alone.
        if (params.shift !== 'none' && isApiProblem(error) && error.status === 403) {
          return this.api.invoke(previewIssueReschedule, { idOrKey: this.data.id, body: { ...body, shift: 'none' } });
        }
        throw error;
      }
    },
  });
  /** The member may move the assignments; unknown while the first preview loads. */
  protected readonly canShift = computed(() => (this.preview.hasValue() ? this.preview.value().canShift : true));
  /** What would be saved. */
  protected readonly shift = computed<RescheduleShift>(() => (this.canShift() ? this.asked() : 'none'));
  protected readonly moved = computed(() =>
    this.preview.hasValue() && this.shift() !== 'none' ? this.preview.value().assignments : [],
  );
  protected readonly blocked = computed(() => this.preview.hasValue() && this.shift() !== 'none' && this.preview.value().blocked);
  protected readonly forceable = computed(() => this.preview.hasValue() && this.preview.value().forceable);
  /** The overloaded days, resource by resource, in words. */
  protected readonly overloads = computed<readonly { name: string; text: string }[]>(() => {
    if (!this.preview.hasValue() || this.shift() === 'none') return [];
    const byResource = new Map<string, OverloadDay[]>();
    for (const day of this.preview.value().overloads) {
      const name = day.resourceName ?? '';
      const days = byResource.get(name);
      if (days) days.push(day);
      else byResource.set(name, [day]);
    }
    const translate = (key: string, params?: Record<string, string>) => this.transloco.translate(key, params);
    return [...byResource].map(([name, days]) => ({
      name,
      text: overloadDaysText(days, this.locale.formattingLocale(), translate),
    }));
  });
  /** Warning mode: saved, the overload flagged. */
  protected readonly warning = computed(() => this.overloads().length > 0 && !this.blocked());
  protected readonly errorKey = computed(() => {
    const error = this.preview.error();
    if (!error) return null;
    return isApiProblem(error) ? error.translationKey : 'errors.unknown';
  });

  protected setUnit(unit: Unit): void {
    this.unit.set(unit);
  }

  protected save(force: boolean): void {
    this.dialogRef.close({ shift: this.shift(), force });
  }
}
