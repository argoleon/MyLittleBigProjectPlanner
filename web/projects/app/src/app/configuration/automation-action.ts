import { ChangeDetectorRef, Component, computed, effect, inject, input } from '@angular/core';
import { ReactiveFormsModule } from '@angular/forms';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { MatSelectModule } from '@angular/material/select';
import { MatSlideToggleModule } from '@angular/material/slide-toggle';
import { TranslocoPipe } from '@jsverse/transloco';
import { AccessRole, NamedRef, TranslatedPipe } from 'ui';

import {
  ASSIGNEES,
  ActionControlName,
  ActionForm,
  Ground,
  MESSAGE_MAX,
  NOTIFIED,
  PLACES,
  PRIORITIES,
  SUMMARY_MAX,
  TEXT_MAX,
  clearChoices,
  problemOf,
  setChoices,
  setInput,
  startValue,
  statusChoices,
} from './automations';
import { CandidatesField } from './candidates-field';
import { SourceValuesField } from './source-values-field';

/** What an action of an automation needs, by its kind (P02-US03). */
@Component({
  selector: 'app-automation-action',
  imports: [
    CandidatesField,
    MatFormFieldModule,
    MatInputModule,
    MatSelectModule,
    MatSlideToggleModule,
    ReactiveFormsModule,
    SourceValuesField,
    TranslatedPipe,
    TranslocoPipe,
  ],
  styleUrl: './automation-action.scss',
  templateUrl: './automation-action.html',
})
export class AutomationActionEditor {
  readonly form = input.required<ActionForm>();
  readonly ground = input.required<Ground>();
  /** The roles of the tenant. */
  readonly roles = input.required<readonly AccessRole[]>();
  /** A schedule starts the rule: nobody made a change. */
  readonly scheduled = input(false);

  protected readonly assignees = ASSIGNEES;
  protected readonly places = PLACES;
  protected readonly priorities = PRIORITIES;
  protected readonly notified = NOTIFIED;
  protected readonly textMax = TEXT_MAX;
  protected readonly summaryMax = SUMMARY_MAX;
  protected readonly messageMax = MESSAGE_MAX;
  protected readonly statuses = computed(() => statusChoices(this.ground().workflows));
  protected readonly clearable = computed(() => clearChoices(this.ground().fields));

  constructor() {
    // The dialog touches the action and puts the errors of the API on it:
    // shown here, whose view nothing else tells.
    const changes = inject(ChangeDetectorRef);
    effect((onCleanup) => {
      const events = this.form().events.subscribe(() => changes.markForCheck());
      onCleanup(() => events.unsubscribe());
    });
  }

  protected settable() {
    return setChoices(this.ground().fields, this.form().controls.field.value);
  }

  protected inputOf() {
    return setInput(this.form().controls.field.value, this.ground().fields);
  }

  private fieldOf() {
    return this.ground().fields.find((f) => `fields.${f.id}` === this.form().controls.field.value);
  }

  /** The source that gives the values of the list field chosen, if one does. */
  protected sourceOf(): string | null {
    return this.fieldOf()?.options.sourceId ?? null;
  }

  /** The active values of the list field chosen. */
  protected valuesOf() {
    return (this.fieldOf()?.options.values ?? []).filter((v) => v.active);
  }

  /** Another field: its value starts again. */
  protected fieldChanged(): void {
    this.form().controls.value.setValue(startValue(this.inputOf()));
  }

  protected isSubtask(): boolean {
    return this.ground().types.find((t) => t.id === this.form().controls.typeId.value)?.isSubtask ?? false;
  }

  /** A sub-task only goes under the ticket. */
  protected typeChanged(): void {
    if (this.isSubtask()) this.form().controls.place.setValue('under');
  }

  protected refs(member: NamedRef | null): NamedRef[] {
    return member ? [member] : [];
  }

  protected setMember(chosen: readonly NamedRef[]): void {
    this.form().controls.member.setValue(chosen[0] ?? null);
  }

  protected problem(name: ActionControlName): string | null {
    return problemOf(this.form(), name);
  }
}
