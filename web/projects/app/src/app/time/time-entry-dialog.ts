import { Component, computed, inject, signal } from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { AbstractControl, FormControl, FormGroup, ReactiveFormsModule, ValidationErrors, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { provideNativeDateAdapter } from '@angular/material/core';
import { MatDatepickerModule } from '@angular/material/datepicker';
import { MAT_DIALOG_DATA, MatDialog, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatSlideToggleModule } from '@angular/material/slide-toggle';
import { TranslocoPipe } from '@jsverse/transloco';
import { Observable } from 'rxjs';
import {
  Api,
  DurationPipe,
  LocaleService,
  TimeEntry,
  createIssueTimeEntry,
  errorTranslationKey,
  fieldErrorTranslationKey,
  formatDuration,
  fromLocalDate,
  isApiProblem,
  parseDuration,
  toLocalDate,
  todayIn,
  updateTimeEntry,
} from 'ui';

/** The most an entry lasts, and a person's day holds: 24 h. */
export const DAY_MINUTES = 24 * 60;
/** Longest comment, as the API checks it. */
export const COMMENT_MAX = 2000;

/** Logs time on a ticket, or changes this entry of it. */
export interface TimeEntryDialogData {
  readonly issue: { readonly id: string; readonly key: string; readonly summary: string };
  /** The entry changed; none to log new time. */
  readonly entry?: TimeEntry;
  /** The time spent on the ticket so far, in minutes. */
  readonly spentMinutes: number;
}

/** Why a typed duration is refused, before asking the API: `invalid` or `out_of_range`. */
export function durationError(text: string): 'required' | 'invalid' | 'out_of_range' | null {
  if (text.trim() === '') return 'required';
  const minutes = parseDuration(text);
  if (minutes === null) return 'invalid';
  return minutes < 1 || minutes > DAY_MINUTES ? 'out_of_range' : null;
}

function durationValidator(control: AbstractControl<string>): ValidationErrors | null {
  const error = durationError(control.value ?? '');
  return error ? { [error]: true } : null;
}

/** The translation key of a duration control's first error. */
export function durationErrorKey(errors: ValidationErrors | null): string {
  if (!errors) return '';
  if (errors['api']) return errors['api'] as string;
  if (errors['invalid']) return 'time.dialog.durationInvalid';
  if (errors['out_of_range']) return 'time.dialog.durationRange';
  return 'errors.field.required';
}

/**
 * Logs time on a ticket, or changes an entry (mockup 19, L10-US01): the
 * day worked (up to today in the member's time zone), the duration as
 * typed (`1h30`, `1.5`, `90m`…), a comment and the billable flag, with the
 * ticket's time spent once saved. Closes with the saved entry.
 */
@Component({
  selector: 'app-time-entry-dialog',
  imports: [
    DurationPipe,
    MatButtonModule,
    MatDatepickerModule,
    MatDialogModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatSlideToggleModule,
    ReactiveFormsModule,
    TranslocoPipe,
  ],
  providers: [provideNativeDateAdapter()],
  templateUrl: './time-entry-dialog.html',
  styleUrl: './time-entry-dialog.scss',
})
export class TimeEntryDialog {
  protected readonly data = inject<TimeEntryDialogData>(MAT_DIALOG_DATA);
  private readonly api = inject(Api);
  private readonly locale = inject(LocaleService);
  private readonly dialogRef = inject<MatDialogRef<TimeEntryDialog, TimeEntry>>(MatDialogRef);
  protected readonly commentMax = COMMENT_MAX;
  protected readonly mode = this.data.entry ? 'edit' : 'create';
  /** The latest day time may be logged on: today, in the member's time zone. */
  protected readonly maxDate = fromLocalDate(todayIn(this.locale.timeZone()));

  protected readonly form = new FormGroup({
    workDate: new FormControl<Date | null>(this.data.entry ? fromLocalDate(this.data.entry.workDate) : this.maxDate, [Validators.required]),
    duration: new FormControl(this.data.entry ? formatDuration(this.data.entry.minutes, this.locale.formattingLocale()) : '', {
      nonNullable: true,
      validators: [durationValidator],
    }),
    comment: new FormControl(this.data.entry?.comment ?? '', { nonNullable: true, validators: [Validators.maxLength(COMMENT_MAX)] }),
    billable: new FormControl(this.data.entry?.billable ?? false, { nonNullable: true }),
  });
  private readonly duration = toSignal(this.form.controls.duration.valueChanges, { initialValue: this.form.controls.duration.value });
  /** The ticket's time spent once saved: this entry's former minutes replaced by the typed ones. */
  protected readonly spentAfter = computed(() => {
    const typed = durationError(this.duration()) ? 0 : (parseDuration(this.duration()) ?? 0);
    return Math.max(0, this.data.spentMinutes - (this.data.entry?.minutes ?? 0) + typed);
  });
  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);
  protected readonly durationErrorKey = durationErrorKey;

  protected async save(): Promise<void> {
    // The API's refusals of the previous try go: it is asked again.
    for (const control of Object.values(this.form.controls)) {
      if (control.hasError('api')) control.updateValueAndValidity();
    }
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    const { workDate, duration, comment, billable } = this.form.getRawValue();
    if (!workDate) return;
    this.saving.set(true);
    this.errorKey.set(null);
    const body = { workDate: toLocalDate(workDate), duration: duration.trim(), comment: comment.trim() || null, billable };
    const entry = this.data.entry;
    try {
      const saved = entry
        ? await this.api.invoke(updateTimeEntry, { id: entry.id, 'If-Match': `"${entry.version}"`, body })
        : await this.api.invoke(createIssueTimeEntry, { idOrKey: this.data.issue.id, body });
      this.dialogRef.close(saved);
    } catch (error) {
      this.showError(error);
    } finally {
      this.saving.set(false);
    }
  }

  /** Field errors on their field; anything else above the form. */
  private showError(error: unknown): void {
    if (!isApiProblem(error)) {
      this.errorKey.set(errorTranslationKey('unknown'));
      return;
    }
    if (error.status === 412) {
      this.errorKey.set('time.dialog.conflict');
      return;
    }
    let placed = false;
    for (const fieldError of error.fieldErrors) {
      const field = fieldError.field === 'minutes' ? 'duration' : fieldError.field;
      if (field === 'duration' || field === 'workDate' || field === 'comment') {
        const control = this.form.controls[field];
        control.setErrors({ api: fieldErrorTranslationKey(fieldError.code) });
        control.markAsTouched();
        placed = true;
      }
    }
    if (!placed) this.errorKey.set(error.translationKey);
  }
}

/** Opens the dialog on `data`; emits the saved entry, or nothing when cancelled. */
export function openTimeEntryDialog(dialog: MatDialog, data: TimeEntryDialogData): Observable<TimeEntry | undefined> {
  return dialog
    .open<TimeEntryDialog, TimeEntryDialogData, TimeEntry>(TimeEntryDialog, { data, width: 'min(560px, 100vw)', autoFocus: 'first-tabbable' })
    .afterClosed();
}
