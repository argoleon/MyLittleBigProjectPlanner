import { Component, computed, inject, resource, signal } from '@angular/core';
import { toObservable, toSignal } from '@angular/core/rxjs-interop';
import { AbstractControl, FormControl, FormGroup, ReactiveFormsModule, ValidationErrors, Validators } from '@angular/forms';
import { MatAutocompleteModule, MatAutocompleteSelectedEvent } from '@angular/material/autocomplete';
import { MatButtonModule } from '@angular/material/button';
import { MatChipsModule } from '@angular/material/chips';
import { provideNativeDateAdapter } from '@angular/material/core';
import { MatDatepickerModule } from '@angular/material/datepicker';
import { MAT_DIALOG_DATA, MatDialog, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatRadioModule } from '@angular/material/radio';
import { MatSelectModule } from '@angular/material/select';
import { MatSlideToggleModule } from '@angular/material/slide-toggle';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import { Observable, debounceTime, filter, firstValueFrom, map, merge } from 'rxjs';
import {
  Api,
  LocalDatePipe,
  LocaleService,
  NonWorkingDayPolicy,
  OverloadDay,
  SeriesMissedPolicy,
  RecurringSeries,
  SlotConflict,
  Resource,
  SeriesFrequency,
  SeriesWeekday,
  createRecurringSeries,
  errorTranslationKey,
  fieldErrorTranslationKey,
  formatLocalDate,
  fromLocalDate,
  getIssueForm,
  isApiProblem,
  listResources,
  parseLocalDate,
  previewRecurringSeries,
  toLocalDate,
  todayIn,
  updateRecurringSeries,
} from 'ui';

import { overloadDaysText } from '../issues/overload-text';
import { durationError, durationErrorKey } from '../time/time-entry-dialog';
import { durationText } from '../time/time-entry-dialog';
import {
  DEFAULT_SLOT,
  EndKind,
  MonthlyMode,
  SeriesFormValue,
  SlotDay,
  SlotTimes,
  WEEKDAYS,
  bodyOf,
  formValueOf,
  monthWeekOf,
  recurrenceOf,
  slotDaysOf,
  slotMinutes,
  slotValid,
  weekdayDate,
  weekdayOf,
} from './series-model';
import { ScopeChoice, chooseScope } from './series-scope-dialog';

/** Creates a recurring series in this project, or changes `series`. */
export interface SeriesDialogData {
  readonly projectId: string;
  readonly projectKey: string;
  readonly projectName: string;
  /** The series to change (L11-US04); none: a new one. */
  readonly series?: RecurringSeries;
  /** Opened from one of its tickets: that occurrence's rule date. */
  readonly occurrenceDate?: string;
}

/** Occurrences previewed. */
export const PREVIEW_SIZE = 6;
/** Resources offered at once in the search. */
const CHOICES = 20;
/** The most resources a series takes. */
export const MAX_RESOURCES = 20;
const PREVIEW_DEBOUNCE_MS = 300;
/** Conflicting days spelled out before the rest are counted. */
export const CONFLICTS_SPELLED_OUT = 5;

export const FREQUENCIES: readonly SeriesFrequency[] = ['daily', 'weekly', 'monthly', 'yearly'];
export const POLICIES: readonly NonWorkingDayPolicy[] = ['next', 'previous', 'skip'];
export const ENDS: readonly EndKind[] = ['never', 'on', 'after'];
export const MISSED: readonly SeriesMissedPolicy[] = ['stay_open', 'close'];

function durationValidator(control: AbstractControl<string>): ValidationErrors | null {
  const error = durationError(control.value ?? '');
  return error ? { [error]: true } : null;
}

/** A slot's end comes after its start. */
function slotEndValidator(control: AbstractControl<string>): ValidationErrors | null {
  const start = control.parent?.get('start')?.value as string | undefined;
  return start && control.value && control.value <= start ? { beforeStart: true } : null;
}

/** The start and end of a slot (L11-US06). */
type SlotGroup = FormGroup<{ start: FormControl<string>; end: FormControl<string> }>;

function slotGroup(times: SlotTimes): SlotGroup {
  const group = new FormGroup({
    start: new FormControl(times.start, { nonNullable: true, validators: [Validators.required] }),
    end: new FormControl(times.end, { nonNullable: true, validators: [Validators.required, slotEndValidator] }),
  });
  group.controls.start.valueChanges.subscribe(() => group.controls.end.updateValueAndValidity({ emitEvent: false }));
  return group;
}

/**
 * The "New recurring task" dialog (mockup 22, L11-US01): the occurrences'
 * title, type and duration; the recurrence (daily, weekly on chosen days,
 * monthly on the start's day or weekday, yearly; every N; from a start; an
 * end on a date, after N or never); what a non-working day does; the
 * resources, the first one's calendar deciding the working days. The next
 * occurrences and the generated rule show as the form changes; one is
 * removed from the series from there. With a duration and resources, the
 * capacity check over the series' horizon (L11-US03): the conflicting days
 * listed, the occurrences concerned marked with an icon and a word. Saving
 * refused for an overload lists its days, and those allowed may force it.
 * At a fixed time (L11-US06): a start and an end per day of the week (or
 * one for every occurrence) instead of the duration; each occurrence shows
 * its slot, and a slot overlapping another booking of a resource is named,
 * the save then refused until changed. Closes with the series created.
 *
 * Given a series, it changes it (L11-US04): the form filled with it, saving
 * asks which occurrences the change applies to (this one when opened from
 * a ticket, this and the following ones, or all), and closes with the
 * series as it then is (the new one of a split).
 */
@Component({
  selector: 'app-series-dialog',
  imports: [
    LocalDatePipe,
    MatAutocompleteModule,
    MatButtonModule,
    MatChipsModule,
    MatDatepickerModule,
    MatDialogModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatRadioModule,
    MatSelectModule,
    MatSlideToggleModule,
    ReactiveFormsModule,
    TranslocoPipe,
  ],
  providers: [provideNativeDateAdapter()],
  templateUrl: './series-dialog.html',
  styleUrl: './series-dialog.scss',
})
export class SeriesDialog {
  protected readonly data = inject<SeriesDialogData>(MAT_DIALOG_DATA);
  private readonly api = inject(Api);
  private readonly locale = inject(LocaleService);
  private readonly transloco = inject(TranslocoService);
  private readonly dialogRef = inject<MatDialogRef<SeriesDialog, RecurringSeries>>(MatDialogRef);
  private readonly dialog = inject(MatDialog);

  protected readonly weekdays = WEEKDAYS;
  protected readonly frequencies = FREQUENCIES;
  protected readonly policies = POLICIES;
  protected readonly ends = ENDS;
  protected readonly missedPolicies = MISSED;
  protected readonly weekdayDate = weekdayDate;
  protected readonly durationErrorKey = durationErrorKey;

  protected readonly form = new FormGroup({
    summary: new FormControl('', { nonNullable: true, validators: [Validators.required, Validators.maxLength(255)] }),
    typeId: new FormControl('', { nonNullable: true, validators: [Validators.required] }),
    duration: new FormControl('', { nonNullable: true, validators: [durationValidator] }),
    frequency: new FormControl<SeriesFrequency>('weekly', { nonNullable: true }),
    interval: new FormControl<number | null>(1, [Validators.required, Validators.min(1), Validators.max(99)]),
    startsOn: new FormControl<Date | null>(fromLocalDate(todayIn(this.locale.timeZone())), [Validators.required]),
    monthlyMode: new FormControl<MonthlyMode>('day', { nonNullable: true }),
    end: new FormControl<EndKind>('never', { nonNullable: true }),
    endsOn: new FormControl<Date | null>(null),
    count: new FormControl<number | null>(10, [Validators.min(1), Validators.max(1000)]),
    nonWorkingDay: new FormControl<NonWorkingDayPolicy>('next', { nonNullable: true }),
    missed: new FormControl<SeriesMissedPolicy>('stay_open', { nonNullable: true }),
    fixedTime: new FormControl(false, { nonNullable: true }),
  });
  /** The slots of each day, kept while hidden (L11-US06): those of the days shown are sent. */
  protected readonly slotControls: Record<SlotDay, SlotGroup> = {
    mo: slotGroup(DEFAULT_SLOT),
    tu: slotGroup(DEFAULT_SLOT),
    we: slotGroup(DEFAULT_SLOT),
    th: slotGroup(DEFAULT_SLOT),
    fr: slotGroup(DEFAULT_SLOT),
    sa: slotGroup(DEFAULT_SLOT),
    su: slotGroup(DEFAULT_SLOT),
    all: slotGroup(DEFAULT_SLOT),
  };
  private readonly slotsForm = new FormGroup(this.slotControls);
  /** Weekly: the days chosen; the start's day at first. */
  protected readonly chosenDays = signal<readonly SeriesWeekday[]>([weekdayOf(toLocalDate(this.form.controls.startsOn.value ?? new Date()))]);
  protected readonly resources = signal<readonly Resource[]>([]);
  /** The rule's dates removed one by one. */
  protected readonly exceptions = signal<readonly string[]>([]);
  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);
  /** The occurrences a change applies to, once chosen. */
  private scope: ScopeChoice | undefined;
  /** Saving refused for an overload: its days, and whether the member may force it. */
  protected readonly refusal = signal<{ days: readonly OverloadDay[]; forceable: boolean } | null>(null);
  /** Saving refused for slots overlapping another booking (L11-US06): them, and how many. */
  protected readonly slotRefusal = signal<{ conflicts: readonly SlotConflict[]; count: number } | null>(null);

  // The types: those of the project but sub-tasks and epics, Task first chosen.
  private readonly issueForm = resource({
    params: () => ({ key: this.data.projectKey }),
    loader: async ({ params }) => {
      const form = await this.api.invoke(getIssueForm, params);
      const task = form.types.find((t) => t.key === 'task') ?? form.types.find((t) => !t.isSubtask && t.color !== 'epic');
      if (task && !this.form.controls.typeId.value) this.form.controls.typeId.setValue(task.id);
      return form;
    },
  });
  protected readonly types = computed(() => (this.issueForm.hasValue() ? this.issueForm.value().types.filter((t) => !t.isSubtask && t.color !== 'epic') : []));

  protected readonly resourceInput = new FormControl<string | Resource>('', { nonNullable: true });
  private readonly search = toSignal(
    this.resourceInput.valueChanges.pipe(
      filter((value): value is string => typeof value === 'string'),
      debounceTime(250),
      map((value) => value.trim()),
    ),
    { initialValue: '' },
  );
  private readonly found = resource({
    params: () => ({ search: this.search() }),
    loader: ({ params }) => this.api.invoke(listResources, { search: params.search || undefined, active: true, limit: CHOICES }),
  });
  protected readonly choices = computed<readonly Resource[]>(() => {
    const chosen = new Set(this.resources().map((r) => r.id));
    return this.found.hasValue() ? this.found.value().items.filter((r) => !chosen.has(r.id)) : [];
  });

  /** The form's values, once quiet. */
  private readonly values = toSignal(
    merge(this.form.valueChanges, this.form.statusChanges, this.slotsForm.valueChanges).pipe(debounceTime(PREVIEW_DEBOUNCE_MS)),
    { initialValue: null },
  );
  /** What the form holds once quiet, as the model reads it: for the preview. */
  protected readonly value = computed<SeriesFormValue>(() => {
    this.values();
    return this.current();
  });

  /** What the form holds now. */
  private current(): SeriesFormValue {
    const raw = this.form.getRawValue();
    return {
      summary: raw.summary,
      typeId: raw.typeId,
      duration: raw.duration,
      frequency: raw.frequency,
      interval: raw.interval,
      startsOn: raw.startsOn ? toLocalDate(raw.startsOn) : null,
      weekdays: this.chosenDays(),
      monthlyMode: raw.monthlyMode,
      end: raw.end,
      endsOn: raw.endsOn ? toLocalDate(raw.endsOn) : null,
      count: raw.count,
      nonWorkingDay: raw.nonWorkingDay,
      missed: raw.missed,
      fixedTime: raw.fixedTime,
      slots: this.slotsForm.getRawValue(),
      resourceIds: this.resources().map((r) => r.id),
      exceptions: this.exceptions(),
    };
  }
  /** What the form shows at once, not waiting for the preview. */
  protected readonly frequency = toSignal(this.form.controls.frequency.valueChanges, { initialValue: this.form.controls.frequency.value });
  protected readonly end = toSignal(this.form.controls.end.valueChanges, { initialValue: this.form.controls.end.value });
  protected readonly fixed = toSignal(this.form.controls.fixedTime.valueChanges, { initialValue: this.form.controls.fixedTime.value });
  /** The days the slots are given for: weekly, the days chosen; otherwise every occurrence. */
  protected readonly slotDays = computed(() => slotDaysOf(this.frequency(), this.chosenDays()));
  private readonly startDate = toSignal(this.form.controls.startsOn.valueChanges, { initialValue: this.form.controls.startsOn.value });
  /** The start, for the monthly choices. */
  protected readonly start = computed(() => {
    const start = this.startDate();
    return start ? toLocalDate(start) : null;
  });
  protected readonly startDay = computed(() => {
    const start = this.start();
    return start ? (parseLocalDate(start)?.day ?? null) : null;
  });
  protected readonly startWeek = computed(() => {
    const start = this.start();
    return start ? String(monthWeekOf(start)) : null;
  });

  protected readonly preview = resource({
    params: () => {
      const intervalOk = this.form.controls.interval.valid;
      const countOk = this.value().end !== 'after' || this.form.controls.count.valid;
      const value = this.value();
      const recurrence = intervalOk && countOk ? recurrenceOf(value) : null;
      if (!recurrence) return undefined;
      // At a fixed time, valid slots let the capacity and the slots be checked.
      if (recurrence.fixedTime) {
        return recurrence.fixedTime.every((slot) => slotValid(slot)) ? recurrence : { ...recurrence, fixedTime: undefined };
      }
      // A valid duration lets the capacity be checked.
      const duration = value.duration.trim();
      return duration && !durationError(duration) ? { ...recurrence, duration } : recurrence;
    },
    // A change leaves the series' own load and slots out of the checks.
    loader: ({ params }) => this.api.invoke(previewRecurringSeries, { limit: PREVIEW_SIZE, seriesId: this.data.series?.id, body: params }),
  });

  /** The capacity check of the preview, as a sentence with its icon; none without one. */
  protected readonly capacityLine = computed(() => {
    const capacity = this.preview.hasValue() ? this.preview.value().capacity : null;
    if (!capacity) return null;
    const count = capacity.conflictCount;
    const amount = count === 0 ? 'none' : count === 1 ? 'one' : 'many';
    return {
      textKey: `recurrence.capacity.${capacity.endless ? 'year' : 'until'}.${amount}`,
      params: {
        count: count.toLocaleString(this.locale.formattingLocale()),
        date: formatLocalDate(capacity.through, this.locale.formattingLocale(), { day: 'numeric', month: 'long', year: 'numeric' }),
      },
      conflicts: count > 0,
      blocking: capacity.mode === 'blocking',
    };
  });
  /** The conflicting days of the preview in words, each with its resource. */
  protected readonly conflictLines = computed(() => {
    const capacity = this.preview.hasValue() ? this.preview.value().capacity : null;
    return capacity ? this.linesOf(capacity.conflicts, capacity.conflictCount) : [];
  });
  /** The days of a refusal in words. */
  protected readonly refusalLines = computed(() => {
    const refusal = this.refusal();
    return refusal ? this.linesOf(refusal.days, refusal.days.length) : [];
  });
  /** The slots check of the preview (L11-US06), as a sentence and the overlaps in words; none without a fixed time. */
  protected readonly slotCheck = computed(() => {
    const slots = this.preview.hasValue() ? this.preview.value().slots : null;
    if (!slots) return null;
    const count = slots.conflictCount;
    const amount = count === 0 ? 'none' : count === 1 ? 'one' : 'many';
    return {
      textKey: `recurrence.slots.${amount}`,
      params: { count: count.toLocaleString(this.locale.formattingLocale()) },
      conflicts: count > 0,
      lines: this.slotLinesOf(slots.conflicts, count),
    };
  });
  /** The slots of a refusal in words. */
  protected readonly slotRefusalLines = computed(() => {
    const refusal = this.slotRefusal();
    return refusal ? this.slotLinesOf(refusal.conflicts, refusal.count) : [];
  });

  constructor() {
    const series = this.data.series;
    if (series) {
      const value = formValueOf(series);
      this.form.patchValue({
        summary: value.summary,
        typeId: value.typeId,
        duration: value.duration,
        frequency: value.frequency,
        interval: value.interval,
        startsOn: value.startsOn ? fromLocalDate(value.startsOn) : null,
        monthlyMode: value.monthlyMode,
        end: value.end,
        endsOn: value.endsOn ? fromLocalDate(value.endsOn) : null,
        count: value.count ?? 10,
        nonWorkingDay: value.nonWorkingDay,
        missed: value.missed,
        fixedTime: value.fixedTime,
      });
      for (const [day, times] of Object.entries(value.slots)) {
        if (times) this.slotControls[day as SlotDay].setValue({ start: times.start, end: times.end });
      }
      this.chosenDays.set(value.weekdays);
      this.exceptions.set(value.exceptions);
      // The chips show the names; nothing else of the resource is read.
      this.resources.set(series.resources.map((r) => ({ id: r.id, displayName: r.name, active: r.active }) as Resource));
    }
    // At a fixed time, the slots give the duration.
    this.syncDuration(this.form.controls.fixedTime.value);
    this.form.controls.fixedTime.valueChanges.subscribe((fixed) => this.syncDuration(fixed));
    // A change answers the refusal: the preview tells again.
    merge(
      this.form.valueChanges,
      this.slotsForm.valueChanges,
      toObservable(this.resources),
      toObservable(this.exceptions),
      toObservable(this.chosenDays),
    ).subscribe(() => {
      this.refusal.set(null);
      this.slotRefusal.set(null);
    });
  }

  private syncDuration(fixed: boolean): void {
    const duration = this.form.controls.duration;
    if (fixed) duration.disable({ emitEvent: false });
    else duration.enable({ emitEvent: false });
  }

  /** The length of the slot of `day` (`3h`); empty when it is not a slot. */
  protected lengthOf(day: SlotDay): string {
    const minutes = slotMinutes(this.slotControls[day].getRawValue());
    return minutes > 0 ? durationText(minutes) : '';
  }

  /** What `conflict` overlaps; mere busy time when it is in a project the user does not see. */
  private bookingOf(conflict: SlotConflict): string {
    if (conflict.busy) return this.transloco.translate('recurrence.slots.busy');
    return conflict.withIssueKey ? `${conflict.withIssueKey} ${conflict.withSummary}` : conflict.withSummary;
  }

  /** `conflicts` (of `total`) in words: the first ones spelled out, the rest counted. */
  private slotLinesOf(conflicts: readonly SlotConflict[], total: number): string[] {
    const locale = this.locale.formattingLocale();
    // The other booking's times in the series' time zone, as the slot's.
    const timeZone = this.data.series?.timeZone ?? this.locale.timeZone();
    const time = new Intl.DateTimeFormat(locale, { hour: '2-digit', minute: '2-digit', timeZone });
    const translate = (key: string, params?: Record<string, string>) => this.transloco.translate(key, params);
    const lines = conflicts.slice(0, CONFLICTS_SPELLED_OUT).map((conflict) =>
      translate('recurrence.slots.line', {
        date: formatLocalDate(conflict.date, locale, { weekday: 'short', day: 'numeric', month: 'short' }),
        start: conflict.start,
        end: conflict.end,
        summary: this.bookingOf(conflict),
        withStart: time.format(new Date(conflict.withStartsAt)),
        withEnd: time.format(new Date(conflict.withEndsAt)),
        resource: conflict.resourceName,
      }),
    );
    const rest = total - lines.length;
    if (rest > 0) lines.push(translate(rest === 1 ? 'assignments.overload.moreOne' : 'assignments.overload.moreMany', { count: String(rest) }));
    return lines;
  }

  /** `days` (of `total`) in words: the first ones spelled out, the rest counted. */
  private linesOf(days: readonly OverloadDay[], total: number): string[] {
    const locale = this.locale.formattingLocale();
    const translate = (key: string, params?: Record<string, string>) => this.transloco.translate(key, params);
    const lines = days.slice(0, CONFLICTS_SPELLED_OUT).map((day) => {
      const text = overloadDaysText([day], locale, translate);
      return day.resourceName ? `${day.resourceName} · ${text}` : text;
    });
    const rest = total - lines.length;
    if (rest > 0) lines.push(translate(rest === 1 ? 'assignments.overload.moreOne' : 'assignments.overload.moreMany', { count: String(rest) }));
    return lines;
  }

  protected toggleDay(day: SeriesWeekday): void {
    const days = this.chosenDays();
    // A weekly series keeps at least one day.
    if (days.includes(day) && days.length === 1) return;
    this.chosenDays.set(days.includes(day) ? days.filter((d) => d !== day) : WEEKDAYS.filter((d) => d === day || days.includes(d)));
  }

  protected readonly nameOf = (value: string | Resource | null): string => (typeof value === 'string' ? value : (value?.displayName ?? ''));

  protected choose(event: MatAutocompleteSelectedEvent): void {
    const chosen = event.option.value as Resource;
    if (this.resources().length < MAX_RESOURCES) this.resources.update((list) => [...list, chosen]);
    this.resourceInput.setValue('');
  }

  protected removeResource(resourceId: string): void {
    this.resources.update((list) => list.filter((r) => r.id !== resourceId));
  }

  /** Removes the occurrence of the rule's date `planned` from the series. */
  protected removeOccurrence(planned: string): void {
    this.exceptions.update((dates) => [...dates, planned].sort());
  }

  protected restore(planned: string): void {
    this.exceptions.update((dates) => dates.filter((d) => d !== planned));
  }

  /** Creates the series beyond its resources' capacity: for members allowed to. */
  protected force(): Promise<void> {
    return this.save(true);
  }

  protected async save(force = false): Promise<void> {
    for (const control of Object.values(this.form.controls)) {
      if (control.hasError('api')) control.updateValueAndValidity();
    }
    const recurrence = bodyOf(this.current());
    const existing = this.data.series;
    // A change keeps the series' time zone and priority, which the form does not show.
    const kept = recurrence && existing ? { ...recurrence, timeZone: existing.timeZone, priority: existing.priority } : recurrence;
    const body = kept && force ? { ...kept, force } : kept;
    const slots = this.form.controls.fixedTime.value ? this.slotDays().map((day) => this.slotControls[day]) : [];
    if (this.form.invalid || !body || slots.some((group) => group.invalid)) {
      this.form.markAllAsTouched();
      for (const group of slots) group.markAllAsTouched();
      return;
    }
    // A change applies to the occurrences chosen; a forced retry keeps the choice.
    let scope = this.scope;
    if (existing && !scope) {
      scope = await firstValueFrom(
        chooseScope(this.dialog, { action: 'change', occurrenceDate: this.data.occurrenceDate, today: todayIn(existing.timeZone) }),
      );
      if (!scope) return;
      this.scope = scope;
    }
    this.saving.set(true);
    this.errorKey.set(null);
    try {
      const series =
        existing && scope
          ? await this.api.invoke(updateRecurringSeries, {
              id: existing.id,
              scope: scope.scope,
              occurrenceDate: scope.occurrenceDate,
              'If-Match': `"${existing.version}"`,
              body,
            })
          : await this.api.invoke(createRecurringSeries, { id: this.data.projectId, body });
      this.dialogRef.close(series);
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
    // Only an overload refusal carries its days, a slot refusal its slots.
    if (error.overload) {
      this.refusal.set({ days: error.overload.days, forceable: error.overload.forceable });
      return;
    }
    if (error.slots) {
      this.slotRefusal.set({ conflicts: error.slots.conflicts, count: error.slots.conflictCount });
      return;
    }
    const controls: Record<string, AbstractControl> = {
      summary: this.form.controls.summary,
      typeId: this.form.controls.typeId,
      duration: this.form.controls.duration,
      durationMinutes: this.form.controls.duration,
      interval: this.form.controls.interval,
      startsOn: this.form.controls.startsOn,
      endsOn: this.form.controls.endsOn,
      count: this.form.controls.count,
    };
    let other: string | null = null;
    for (const fieldError of error.fieldErrors) {
      const control = controls[fieldError.field];
      if (control) {
        control.setErrors({ api: fieldErrorTranslationKey(fieldError.code) });
        control.markAsTouched();
      } else {
        other ??= fieldErrorTranslationKey(fieldError.code);
      }
    }
    if (other || error.fieldErrors.length === 0) this.errorKey.set(other ?? error.translationKey);
  }
}

/** Opens the dialog for `data`; emits the series created, or nothing when cancelled. */
export function openSeriesDialog(dialog: MatDialog, data: SeriesDialogData): Observable<RecurringSeries | undefined> {
  return dialog
    .open<SeriesDialog, SeriesDialogData, RecurringSeries>(SeriesDialog, { data, width: 'min(880px, 100vw)', autoFocus: 'first-tabbable' })
    .afterClosed();
}
