import { ChangeDetectorRef, Component, DestroyRef, ElementRef, Injector, afterNextRender, computed, inject, resource, signal } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { ReactiveFormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MAT_DIALOG_DATA, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatSelectModule } from '@angular/material/select';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  Automation,
  LocaleService,
  TranslatableInput,
  TranslatedPipe,
  createAutomation,
  errorTranslationKey,
  isApiProblem,
  listTransitionRoles,
  updateAutomation,
  weekdayNames,
} from 'ui';

import { QueryEditor } from '../search/query-editor';
import { AutomationActionEditor } from './automation-action';
import {
  ACTION_KINDS,
  ActionForm,
  FREQUENCIES,
  Ground,
  MAX_ACTIONS,
  NAME_MAX,
  TRIGGER_KINDS,
  TriggerControls,
  WEEKDAYS,
  actionForm,
  automationForm,
  automationValue,
  moveAction,
  placeProblems,
  problemOf,
  problemOfControl,
  revalidate,
  statusChoices,
  watchedChoices,
} from './automations';

/** A rule to change, or a new one, and what it may name. */
export interface AutomationDialogData {
  readonly configId: string;
  readonly rule: Automation | null;
  readonly ground: Ground;
}

/**
 * An automation (P02-US03): when it starts, if which condition holds, then
 * what it does, in order. Saved in the draft; closes with the rule saved.
 */
@Component({
  selector: 'app-automation-dialog',
  imports: [
    AutomationActionEditor,
    MatButtonModule,
    MatDialogModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatSelectModule,
    QueryEditor,
    ReactiveFormsModule,
    TranslatableInput,
    TranslatedPipe,
    TranslocoPipe,
  ],
  styleUrl: './automation-dialog.scss',
  templateUrl: './automation-dialog.html',
})
export class AutomationDialog {
  protected readonly data = inject<AutomationDialogData>(MAT_DIALOG_DATA);
  private readonly api = inject(Api);
  private readonly dialogRef = inject<MatDialogRef<AutomationDialog, Automation>>(MatDialogRef);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  private readonly injector = inject(Injector);
  private readonly locale = inject(LocaleService);

  protected readonly triggerKinds = TRIGGER_KINDS;
  protected readonly actionKinds = ACTION_KINDS;
  protected readonly frequencies = FREQUENCIES;
  protected readonly weekdays = WEEKDAYS;
  protected readonly nameMax = NAME_MAX;
  protected readonly maxActions = MAX_ACTIONS;
  protected readonly weekdayNames = computed(() => weekdayNames(this.locale.formattingLocale()));
  protected readonly watched = watchedChoices(this.data.ground.fields);
  protected readonly statuses = statusChoices(this.data.ground.workflows);

  protected readonly form = automationForm(this.data.rule, this.data.ground);
  private readonly roleList = resource({ loader: () => this.api.invoke(listTransitionRoles, {}) });
  protected readonly roles = computed(() => (this.roleList.hasValue() ? this.roleList.value() : []));
  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);
  private readonly idempotencyKey = crypto.randomUUID();

  constructor() {
    // What the configuration no longer has is said from the start: once the
    // fields are bound, which checks them anew.
    const problems = this.data.rule?.problems ?? [];
    if (problems.length > 0) afterNextRender(() => placeProblems(this.form, problems));
    const changes = inject(ChangeDetectorRef);
    this.form.events.pipe(takeUntilDestroyed(inject(DestroyRef))).subscribe(() => changes.markForCheck());
  }

  protected isScheduled(): boolean {
    return this.form.controls.trigger.controls.kind.value === 'scheduled';
  }

  /** A schedule needs a condition, the others do not. */
  protected triggerChanged(): void {
    this.form.controls.condition.updateValueAndValidity();
  }

  protected setCondition(query: string): void {
    const { condition } = this.form.controls;
    if (query !== condition.value) condition.setValue(query);
  }

  protected conditionProblem(): string | null {
    const { condition } = this.form.controls;
    return condition.touched ? problemOfControl(condition) : null;
  }

  protected triggerProblem(name: keyof TriggerControls): string | null {
    return problemOf(this.form.controls.trigger, name);
  }

  protected add(): void {
    const { actions } = this.form.controls;
    if (actions.length >= MAX_ACTIONS) return;
    actions.push(actionForm(null, this.data.ground));
    this.focus('.action-item:last-child .action-kind');
  }

  // The buttons name their action, whose position is read now: the one the
  // list shows may be a change behind (two quick presses).
  protected remove(action: ActionForm): void {
    const { actions } = this.form.controls;
    const index = actions.controls.indexOf(action);
    if (index < 0 || actions.length === 1) return;
    actions.removeAt(index);
    this.focus('button.add-action');
  }

  /** Moves `action` one place up (-1) or down (1). */
  protected shift(action: ActionForm, by: -1 | 1): void {
    const { actions } = this.form.controls;
    const from = actions.controls.indexOf(action);
    if (from >= 0) moveAction(actions, from, from + by);
  }

  protected async save(): Promise<void> {
    if (this.saving()) return;
    revalidate(this.form);
    this.form.markAllAsTouched();
    this.errorKey.set(null);
    if (this.form.invalid) {
      this.errorKey.set('config.automations.incomplete');
      return;
    }
    this.saving.set(true);
    const { configId: id, rule, ground } = this.data;
    const body = automationValue(this.form, ground.fields);
    try {
      const saved = rule
        ? await this.api.invoke(updateAutomation, { id, automationId: rule.id, 'If-Match': `"${rule.version}"`, body })
        : await this.api.invoke(createAutomation, { id, 'Idempotency-Key': this.idempotencyKey, body });
      this.dialogRef.close(saved);
    } catch (error) {
      const placed = isApiProblem(error) && error.fieldErrors.length > 0 && placeProblems(this.form, error.fieldErrors).length === 0;
      if (placed) this.errorKey.set('config.automations.incomplete');
      else this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
    } finally {
      this.saving.set(false);
    }
  }

  private focus(selector: string): void {
    afterNextRender(() => this.host.nativeElement.querySelector<HTMLElement>(selector)?.focus(), { injector: this.injector });
  }
}
