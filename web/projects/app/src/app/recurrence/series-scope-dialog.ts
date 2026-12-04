import { Component, inject } from '@angular/core';
import { FormControl, FormGroup, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { provideNativeDateAdapter } from '@angular/material/core';
import { MatDatepickerModule } from '@angular/material/datepicker';
import { MAT_DIALOG_DATA, MatDialog, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { MatRadioModule } from '@angular/material/radio';
import { TranslocoPipe } from '@jsverse/transloco';
import { Observable } from 'rxjs';
import { LocalDatePipe, fromLocalDate, toLocalDate } from 'ui';

/** Which occurrences of a series a change or a deletion applies to. */
export type SeriesEditScope = 'this' | 'following' | 'all';

/** What a change or a deletion of a series applies to. */
export interface ScopeChoice {
  readonly scope: SeriesEditScope;
  /** `this`: the occurrence's rule date; `following`: the first day concerned. */
  readonly occurrenceDate?: string;
}

/** Asks which occurrences a change or a deletion applies to. */
export interface ScopeDialogData {
  readonly action: 'change' | 'delete';
  /** The occurrence it comes from (a ticket's rule date); none from the series' page. */
  readonly occurrenceDate?: string;
  /** Today in the series' time zone: the earliest day "following" takes. */
  readonly today: string;
}

/**
 * The scope of a series' change or deletion (L11-US04): this occurrence
 * (from one of its tickets), this and the following ones (from a chosen
 * day, from the series' page), or all; it tells that past and completed
 * occurrences, and those edited on their own, are kept.
 */
@Component({
  selector: 'app-series-scope-dialog',
  imports: [
    LocalDatePipe,
    MatButtonModule,
    MatDatepickerModule,
    MatDialogModule,
    MatFormFieldModule,
    MatInputModule,
    MatRadioModule,
    ReactiveFormsModule,
    TranslocoPipe,
  ],
  providers: [provideNativeDateAdapter()],
  templateUrl: './series-scope-dialog.html',
  styleUrl: './series-scope-dialog.scss',
})
export class SeriesScopeDialog {
  protected readonly data = inject<ScopeDialogData>(MAT_DIALOG_DATA);
  private readonly dialogRef = inject<MatDialogRef<SeriesScopeDialog, ScopeChoice>>(MatDialogRef);

  protected readonly scopes: readonly SeriesEditScope[] = this.data.occurrenceDate ? ['this', 'following', 'all'] : ['following', 'all'];
  protected readonly minDate = fromLocalDate(this.data.today);
  protected readonly form = new FormGroup({
    scope: new FormControl<SeriesEditScope>(this.data.occurrenceDate ? 'this' : 'all', { nonNullable: true }),
    from: new FormControl<Date | null>(fromLocalDate(this.data.today), [Validators.required]),
  });

  protected confirm(): void {
    const { scope, from } = this.form.getRawValue();
    if (scope === 'all') {
      this.dialogRef.close({ scope });
      return;
    }
    if (this.data.occurrenceDate) {
      this.dialogRef.close({ scope, occurrenceDate: this.data.occurrenceDate });
      return;
    }
    if (!from) {
      this.form.markAllAsTouched();
      return;
    }
    this.dialogRef.close({ scope, occurrenceDate: toLocalDate(from) });
  }
}

/** Asks which occurrences `data` applies to; emits the choice, or nothing when cancelled. */
export function chooseScope(dialog: MatDialog, data: ScopeDialogData): Observable<ScopeChoice | undefined> {
  return dialog.open<SeriesScopeDialog, ScopeDialogData, ScopeChoice>(SeriesScopeDialog, { data, width: 'min(520px, 100vw)' }).afterClosed();
}
