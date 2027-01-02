import { Component, ElementRef, Injector, afterNextRender, computed, inject, input, output } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatButtonToggleModule } from '@angular/material/button-toggle';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatSelectModule } from '@angular/material/select';
import { TranslocoPipe } from '@jsverse/transloco';
import { AccessRole, ConditionMode, ConditionOperator, ConfigField, NamedRef, TranslatedPipe } from 'ui';

import { CandidatesField } from './candidates-field';
import { SourceValuesField } from './source-values-field';
import {
  CATEGORIES,
  CONDITION_KINDS,
  GroupDraft,
  ItemDraft,
  MAX_DEPTH,
  PERSONS,
  QUANTIFIERS,
  RELATIONS,
  TestDraft,
  conditionInput,
  listChoices,
  missing,
  newGroup,
  newTest,
  operatorsOf,
} from './conditions';

/**
 * A group of conditions of a transition (P02-US02): whether all or one of
 * them must hold, each with what its kind takes, and the groups inside it.
 * It edits nothing in place: every change gives the group anew.
 */
@Component({
  selector: 'app-condition-group',
  imports: [
    CandidatesField,
    MatButtonModule,
    MatButtonToggleModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatSelectModule,
    SourceValuesField,
    TranslatedPipe,
    TranslocoPipe,
  ],
  templateUrl: './condition-group.html',
  styleUrl: './condition-group.scss',
})
export class ConditionGroupEditor {
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  private readonly injector = inject(Injector);

  readonly group = input.required<GroupDraft>();
  readonly roles = input.required<readonly AccessRole[]>();
  readonly fields = input.required<readonly ConfigField[]>();
  /** Its place among the conditions, `2.1`; empty: the first group. */
  readonly place = input('');
  /** Says what each condition misses. */
  readonly showMissing = input(false);
  /** No more conditions: the most a transition takes. */
  readonly full = input(false);
  readonly changed = output<GroupDraft>();

  protected readonly kinds = CONDITION_KINDS;
  protected readonly persons = PERSONS;
  protected readonly quantifiers = QUANTIFIERS;
  protected readonly categories = CATEGORIES;
  protected readonly relations = RELATIONS;

  protected readonly canNest = computed(() => this.place().split('.').filter(Boolean).length + 1 < MAX_DEPTH);

  protected placeOf(index: number): string {
    return this.place() ? `${this.place()}.${index + 1}` : `${index + 1}`;
  }

  protected problemOf(item: ItemDraft): string | null {
    if (item.kind !== 'group' && item.error) return item.error;
    return this.showMissing() ? missing(item, this.fields()) : null;
  }

  protected fieldOf(test: TestDraft): ConfigField | undefined {
    return this.fields().find((f) => f.id === test.fieldId);
  }

  protected operatorsOf(test: TestDraft): readonly ConditionOperator[] {
    return operatorsOf(this.fieldOf(test));
  }

  protected inputOf(test: TestDraft) {
    return conditionInput(this.fieldOf(test), test.operator);
  }

  /** The operators of dates have words of their own. */
  protected operatorKey(test: TestDraft, operator: ConditionOperator): string {
    const kind = this.fieldOf(test)?.kind;
    const time = (kind === 'date' || kind === 'date_time') && !['equals', 'not_equals', 'is_empty', 'is_not_empty'].includes(operator);
    return `config.workflows.rules.advanced.operators.${time ? 'time.' : ''}${operator}`;
  }

  protected choicesOf(test: TestDraft) {
    return listChoices(this.fieldOf(test)).filter((c) => c.value.active || c.value.id === test.value);
  }

  protected refs(value: unknown): NamedRef[] {
    return value ? [value as NamedRef] : [];
  }

  protected setMode(mode: ConditionMode): void {
    this.changed.emit({ ...this.group(), mode });
  }

  /** `item` with `changes`, what the API said of it forgotten. */
  protected set(item: TestDraft, changes: Partial<TestDraft>): void {
    this.replace(item, { ...item, error: undefined, ...changes });
  }

  protected setKind(item: TestDraft, kind: TestDraft['kind']): void {
    this.replace(item, { ...newTest(kind), uid: item.uid });
  }

  protected setField(item: TestDraft, fieldId: string): void {
    const field = this.fields().find((f) => f.id === fieldId);
    const operator = operatorsOf(field)[0] ?? null;
    this.set(item, { fieldId, operator, value: conditionInput(field, operator) === 'checkbox' ? true : null });
  }

  protected replace(item: ItemDraft, by: ItemDraft): void {
    const group = this.group();
    this.changed.emit({ ...group, items: group.items.map((i) => (i.uid === item.uid ? by : i)) });
  }

  protected add(nested: boolean): void {
    const group = this.group();
    const item = nested ? newGroup(group.mode === 'all' ? 'any' : 'all', [newTest()]) : newTest();
    this.changed.emit({ ...group, items: [...group.items, item] });
    this.focus(`[data-condition="${item.uid}"] mat-select, [data-condition="${item.uid}"] button`);
  }

  protected remove(item: ItemDraft): void {
    const group = this.group();
    this.changed.emit({ ...group, items: group.items.filter((i) => i.uid !== item.uid) });
    this.focus(':scope > .add button');
  }

  /** The focus follows what was added, and is not lost with what was removed. */
  private focus(selector: string): void {
    afterNextRender(() => this.host.nativeElement.querySelector<HTMLElement>(selector)?.focus(), { injector: this.injector });
  }
}
