import { ChangeDetectorRef, Component, ElementRef, Injector, afterNextRender, effect, inject, input, signal } from '@angular/core';
import { ReactiveFormsModule } from '@angular/forms';
import { MatAutocompleteModule, MatAutocompleteSelectedEvent } from '@angular/material/autocomplete';
import { MatButtonModule } from '@angular/material/button';
import { MatChipsModule } from '@angular/material/chips';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatSelectModule } from '@angular/material/select';
import { MatSlideToggleModule } from '@angular/material/slide-toggle';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import {
  AccessRole,
  Api,
  ConfigField,
  ConfigScreen,
  GrantCandidate,
  HolderKind,
  LocaleService,
  NamedRef,
  TranslatedPipe,
  listTransitionCandidates,
  Translations,
  resolveLabel,
} from 'ui';

import { ConditionGroupEditor } from './condition-group';
import { GroupDraft, MAX_CONDITIONS, countOf, groupOfWho, groupTexts } from './conditions';
import { isCalculated } from './formulas';
import { SourceNames } from './source-names';
import { SourceValuesField } from './source-values-field';
import {
  ASSIGN_TARGETS,
  COMMENT_MAX,
  POST_FUNCTION_KINDS,
  PostFunctionForm,
  RulesForm,
  movePostFunction,
  postFunctionForm,
  valueInput,
} from './transition-rules';

/**
 * The rules of a transition, in its dialog (L04-US05): who may take it
 * (roles, groups found by name), the fields it requires, and its
 * post-functions in their order, each with what its kind takes.
 */
@Component({
  selector: 'app-transition-rules',
  imports: [
    ConditionGroupEditor,
    MatAutocompleteModule,
    MatButtonModule,
    MatChipsModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatSelectModule,
    MatSlideToggleModule,
    ReactiveFormsModule,
    SourceValuesField,
    TranslatedPipe,
    TranslocoPipe,
  ],
  styleUrl: './transition-rules-editor.scss',
  templateUrl: './transition-rules-editor.html',
})
export class TransitionRulesEditor {
  private readonly api = inject(Api);
  private readonly transloco = inject(TranslocoService);
  private readonly sourceNames = inject(SourceNames);
  private readonly locale = inject(LocaleService);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  private readonly injector = inject(Injector);

  readonly form = input.required<RulesForm>();
  /** The roles of the tenant. */
  readonly roles = input.required<readonly AccessRole[]>();
  /** The fields of the configuration. */
  readonly fields = input.required<readonly ConfigField[]>();
  /** Its transition screens. */
  readonly screens = input<readonly ConfigScreen[]>([]);

  protected readonly kinds = POST_FUNCTION_KINDS;
  protected readonly targets = ASSIGN_TARGETS;
  protected readonly commentMax = COMMENT_MAX;
  protected readonly groupOptions = signal<NamedRef[]>([]);
  protected readonly memberOptions = signal<GrantCandidate[]>([]);
  private searches = 0;

  constructor() {
    // The dialog touches the conditions and puts the errors of the API on
    // them: shown here, whose view nothing else tells.
    const changes = inject(ChangeDetectorRef);
    effect((onCleanup) => {
      const events = this.form().controls.group.events.subscribe(() => changes.markForCheck());
      onCleanup(() => events.unsubscribe());
    });
  }

  protected isFull(group: GroupDraft): boolean {
    return countOf(group) >= MAX_CONDITIONS;
  }

  /** The roles and groups chosen, to combine with other conditions. */
  protected combine(): void {
    const { roleIds, groups, group } = this.form().controls;
    this.setGroup(groupOfWho(roleIds.value, groups.value));
    roleIds.setValue([]);
    groups.setValue([]);
    group.markAsUntouched();
    this.focus('app-condition-group mat-select');
  }

  /** No more conditions: whoever may edit the ticket. */
  protected clearConditions(): void {
    this.setGroup(null);
    this.focus('button.combine');
  }

  protected setGroup(group: GroupDraft | null): void {
    this.form().controls.group.setValue(group);
    this.form().controls.group.markAsDirty();
  }

  /** What the complete conditions of `group` say. */
  protected summary(group: GroupDraft): string[] {
    const label = (labels: Translations) => resolveLabel(labels, this.locale.language());
    return groupTexts(group, {
      t: (name, params) => this.transloco.translate(name, params),
      label,
      fields: this.fields(),
      sourceValue: (source, id) => this.sourceNames.nameOf(source, id),
      role: (id) => {
        const role = this.roles().find((r) => r.id === id);
        return role && label(role.labelTranslations);
      },
    });
  }

  private focus(selector: string): void {
    afterNextRender(() => this.host.nativeElement.querySelector<HTMLElement>(selector)?.focus(), { injector: this.injector });
  }

  /** The fields people fill in: a calculated one is never required, set nor cleared. */
  protected entered(): ConfigField[] {
    return this.fields().filter((f) => !isCalculated(f));
  }

  /** The fields "Set a field" can give a value to here. */
  protected settable(): ConfigField[] {
    return this.entered().filter((f) => valueInput(f.kind) !== null);
  }

  protected inputOf(post: PostFunctionForm): ReturnType<typeof valueInput> {
    return valueInput(this.fields().find((f) => f.id === post.controls.fieldId.value)?.kind);
  }

  private fieldOf(post: PostFunctionForm): ConfigField | undefined {
    return this.fields().find((f) => f.id === post.controls.fieldId.value);
  }

  /** The source that gives the values of the list field of `post`, if one does. */
  protected sourceOf(post: PostFunctionForm): string | null {
    return this.fieldOf(post)?.options.sourceId ?? null;
  }

  protected setValue(post: PostFunctionForm, value: unknown): void {
    post.controls.value.setValue(value);
    post.controls.value.markAsDirty();
  }

  /** The active values of the list field of `post`. */
  protected valuesOf(post: PostFunctionForm) {
    return (this.fieldOf(post)?.options.values ?? []).filter((v) => v.active);
  }

  /** The groups or members whose name holds `text`. */
  protected async search(text: string, kind: HolderKind): Promise<void> {
    const search = ++this.searches;
    const found = await this.api.invoke(listTransitionCandidates, { search: text.trim() || undefined, limit: 10 });
    if (search !== this.searches) return;
    const matching = found.filter((c) => c.kind === kind);
    if (kind === 'group') this.groupOptions.set(matching.map((c) => ({ id: c.id, name: c.name })));
    else this.memberOptions.set(matching);
  }

  protected addGroup(event: MatAutocompleteSelectedEvent, input: HTMLInputElement): void {
    const group = event.option.value as NamedRef;
    const groups = this.form().controls.groups;
    if (!groups.value.some((g) => g.id === group.id)) groups.setValue([...groups.value, group]);
    groups.markAsDirty();
    input.value = '';
    this.groupOptions.set([]);
  }

  protected removeGroup(group: NamedRef): void {
    const groups = this.form().controls.groups;
    groups.setValue(groups.value.filter((g) => g.id !== group.id));
    groups.markAsDirty();
  }

  protected chooseMember(post: PostFunctionForm, event: MatAutocompleteSelectedEvent): void {
    const member = event.option.value as GrantCandidate;
    post.controls.member.setValue({ id: member.id, name: member.name });
    post.controls.member.markAsDirty();
  }

  protected memberName = (member: NamedRef | GrantCandidate | string | null): string =>
    typeof member === 'string' ? member : (member?.name ?? '');

  protected add(): void {
    this.form().controls.postFunctions.push(postFunctionForm(null, null, this.fields()));
  }

  // The buttons name their post-function, whose position is read now: the
  // one the list shows may be a change behind (two quick presses).
  protected remove(post: PostFunctionForm): void {
    const posts = this.form().controls.postFunctions;
    const index = posts.controls.indexOf(post);
    if (index >= 0) posts.removeAt(index);
  }

  /** Moves `post` one place up (-1) or down (1). */
  protected shift(post: PostFunctionForm, by: -1 | 1): void {
    const posts = this.form().controls.postFunctions;
    const from = posts.controls.indexOf(post);
    if (from >= 0) movePostFunction(posts, from, from + by);
  }

  /** A new field for "Set a field": its value starts again. */
  protected fieldChanged(post: PostFunctionForm): void {
    const input = this.inputOf(post);
    post.controls.value.setValue(input === 'checkbox' ? false : input === 'multi' ? [] : null);
  }
}
