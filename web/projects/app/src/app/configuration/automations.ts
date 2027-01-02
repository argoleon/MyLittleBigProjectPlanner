import { moveItemInArray } from '@angular/cdk/drag-drop';
import { AbstractControl, FormArray, FormControl, FormGroup, ValidationErrors, Validators } from '@angular/forms';
import {
  Automation,
  AutomationAction,
  AutomationActionDone,
  AutomationActionKind,
  AutomationAssignee,
  AutomationBody,
  AutomationFailure,
  AutomationFrequency,
  AutomationPlace,
  AutomationRuleProblem,
  AutomationRunStatus,
  AutomationTrigger,
  AutomationTriggerKind,
  ConfigField,
  IssuePriority,
  IssueType,
  NamedRef,
  NotificationRecipientKind,
  TransitionRuleReferences,
  Translations,
  TranslationsForm,
  Workflow,
  fieldErrorTranslationKey,
  translationLanguage,
  translationsForm,
  translationsValue,
} from 'ui';

import { isCalculated } from './formulas';
import { recipientsOf } from './notifications';
import { ValueInput, apiValue, formValue, valueInput } from './transition-rules';

/**
 * The automations of a configuration as their tab shows and edits them
 * (P02-US03): the form of a rule, where the errors of the API go in it, and
 * what a rule and its runs say in words.
 */

export const TRIGGER_KINDS: readonly AutomationTriggerKind[] = ['created', 'field_changed', 'transitioned', 'commented', 'scheduled'];
export const ACTION_KINDS: readonly AutomationActionKind[] = [
  'set_field',
  'clear_field',
  'transition',
  'assign',
  'comment',
  'create_ticket',
  'notify',
];
export const FREQUENCIES: readonly AutomationFrequency[] = ['daily', 'weekly', 'monthly'];
/** From Monday to Sunday. */
export const WEEKDAYS: readonly number[] = [1, 2, 3, 4, 5, 6, 7];
export const ASSIGNEES: readonly AutomationAssignee[] = ['author', 'reporter', 'member', 'nobody'];
export const PLACES: readonly AutomationPlace[] = ['under', 'linked', 'alone'];
export const RUN_STATUSES: readonly AutomationRunStatus[] = ['done', 'failed', 'stopped', 'limited'];
export const PRIORITIES: readonly IssuePriority[] = ['highest', 'high', 'medium', 'low', 'lowest'];
/** The people of the ticket a rule may notify: it mentions nobody. */
export const NOTIFIED: readonly NotificationRecipientKind[] = ['reporter', 'assignee', 'watchers'];

/** The limits of the API. */
export const MAX_RULES = 50;
export const MAX_ACTIONS = 10;
export const NAME_MAX = 100;
export const TEXT_MAX = 2000;
export const SUMMARY_MAX = 255;
export const MESSAGE_MAX = 500;
export const MAX_IN_DAYS = 3650;

/** The fields every ticket has, as the API names them. */
const SYSTEM_FIELDS = ['summary', 'description', 'priority', 'assigneeId', 'startDate', 'dueDate'] as const;
const CUSTOM = 'fields.';

/** What the rules of a configuration may name. */
export interface Ground {
  readonly fields: readonly ConfigField[];
  readonly workflows: readonly Workflow[];
  readonly types: readonly IssueType[];
  readonly references: TransitionRuleReferences | null;
}

/** An entry of a list: a translation key, or the labels of something of the configuration. */
export interface Choice {
  readonly id: string;
  readonly key?: string;
  readonly labels?: Translations;
  /** The workflow of a status, when there are several. */
  readonly of?: Translations;
}

function customField(name: string | null | undefined, fields: readonly ConfigField[]): ConfigField | undefined {
  return name?.startsWith(CUSTOM) ? fields.find((f) => f.id === name.slice(CUSTOM.length)) : undefined;
}

function choicesOf(system: readonly string[], fields: readonly ConfigField[]): Choice[] {
  return [
    ...system.map((id) => ({ id, key: `config.automations.fields.${id}` })),
    ...fields.map((field) => ({ id: CUSTOM + field.id, labels: field.labelTranslations })),
  ];
}

/** The fields people fill in: a calculated one follows the others. */
function entered(fields: readonly ConfigField[]): ConfigField[] {
  return fields.filter((f) => !isCalculated(f));
}

/** The fields a rule may watch. */
export function watchedChoices(fields: readonly ConfigField[]): Choice[] {
  return choicesOf(SYSTEM_FIELDS, entered(fields));
}

/** How the value of a field is entered; null: only through the API. */
export type SetInput = ValueInput | 'priority';

export function setInput(name: string | null | undefined, fields: readonly ConfigField[]): SetInput | null {
  if (name === 'priority') return 'priority';
  if (name === 'startDate' || name === 'dueDate') return 'date';
  return valueInput(customField(name, fields)?.kind);
}

/**
 * The fields a rule may set, `current` among them even if its value is only
 * entered through the API; people are assigned, texts are the members'.
 */
export function setChoices(fields: readonly ConfigField[], current: string | null): Choice[] {
  const settable = entered(fields).filter((f) => valueInput(f.kind) !== null || CUSTOM + f.id === current);
  return choicesOf(['priority', 'startDate', 'dueDate'], settable);
}

/** The fields a rule may clear: a ticket always has a priority. */
export function clearChoices(fields: readonly ConfigField[]): Choice[] {
  return choicesOf(['startDate', 'dueDate'], entered(fields));
}

/** The statuses, with their workflow when there are several. */
export function statusChoices(workflows: readonly Workflow[]): Choice[] {
  return workflows.flatMap((workflow) =>
    workflow.statuses.map((status) => ({
      id: status.id,
      labels: status.labelTranslations,
      of: workflows.length > 1 ? workflow.labelTranslations : undefined,
    })),
  );
}

// --- The form ---------------------------------------------------------------

/** What starts a rule, as the form holds it. */
export interface TriggerControls {
  kind: FormControl<AutomationTriggerKind>;
  fields: FormControl<string[]>;
  statusIds: FormControl<string[]>;
  frequency: FormControl<AutomationFrequency>;
  weekdays: FormControl<number[]>;
  day: FormControl<number | null>;
  time: FormControl<string>;
}

/** An action as the form holds it: what every kind may need, of which it sends its own. */
export interface ActionControls {
  kind: FormControl<AutomationActionKind>;
  field: FormControl<string | null>;
  /** A date: the one entered, or so many days from the run. */
  dateAs: FormControl<'value' | 'in_days'>;
  value: FormControl<unknown>;
  inDays: FormControl<number | null>;
  statusId: FormControl<string | null>;
  assignTo: FormControl<AutomationAssignee>;
  /** The member, with their name to show. */
  member: FormControl<NamedRef | null>;
  text: FormControl<string>;
  public: FormControl<boolean>;
  typeId: FormControl<string | null>;
  place: FormControl<AutomationPlace>;
  summary: FormControl<string>;
  description: FormControl<string>;
  kinds: FormControl<NotificationRecipientKind[]>;
  roleIds: FormControl<string[]>;
  groups: FormControl<NamedRef[]>;
  members: FormControl<NamedRef[]>;
  message: FormControl<string>;
}

export type TriggerForm = FormGroup<TriggerControls>;
export type ActionForm = FormGroup<ActionControls>;
export type ActionControlName = keyof ActionControls;

export interface AutomationControls {
  name: TranslationsForm;
  trigger: TriggerForm;
  condition: FormControl<string>;
  actions: FormArray<ActionForm>;
}

export type AutomationForm = FormGroup<AutomationControls>;

const within = (value: number, min: number, max: number) => Number.isInteger(value) && value >= min && value <= max;
const blank = (text: string) => text.trim() === '';

/** What is wrong in the trigger, by control: the codes of the API. Only what its kind takes counts. */
function triggerErrors(control: AbstractControl): ValidationErrors | null {
  const trigger = (control as TriggerForm).getRawValue();
  if (trigger.kind !== 'scheduled') return null;
  const errors: ValidationErrors = {};
  if (blank(trigger.time)) errors['time'] = 'required';
  if (trigger.frequency === 'weekly' && trigger.weekdays.length === 0) errors['weekdays'] = 'required';
  if (trigger.frequency === 'monthly') {
    if (trigger.day === null) errors['day'] = 'required';
    else if (!within(trigger.day, 1, 31)) errors['day'] = 'out_of_range';
  }
  return Object.keys(errors).length > 0 ? errors : null;
}

/** What is wrong in an action, by control, as for the trigger. */
function actionErrors(fields: readonly ConfigField[]) {
  return (control: AbstractControl): ValidationErrors | null => {
    const action = (control as ActionForm).getRawValue();
    const errors: ValidationErrors = {};
    switch (action.kind) {
      case 'set_field': {
        if (!action.field) errors['field'] = 'required';
        else {
          const input = setInput(action.field, fields);
          if (input === 'date' && action.dateAs === 'in_days') {
            if (action.inDays === null) errors['inDays'] = 'required';
            else if (!within(action.inDays, -MAX_IN_DAYS, MAX_IN_DAYS)) errors['inDays'] = 'out_of_range';
          } else if (isEmpty(valueOf(input, action.value))) errors['value'] = 'required';
        }
        break;
      }
      case 'clear_field':
        if (!action.field) errors['field'] = 'required';
        break;
      case 'transition':
        if (!action.statusId) errors['statusId'] = 'required';
        break;
      case 'assign':
        if (action.assignTo === 'member' && !action.member) errors['member'] = 'required';
        break;
      case 'comment':
        if (blank(action.text)) errors['text'] = 'required';
        break;
      case 'create_ticket':
        if (!action.typeId) errors['typeId'] = 'required';
        if (blank(action.summary)) errors['summary'] = 'required';
        break;
      case 'notify':
        if (action.kinds.length + action.roleIds.length + action.groups.length + action.members.length === 0) errors['kinds'] = 'required';
        if (blank(action.message)) errors['message'] = 'required';
        break;
    }
    return Object.keys(errors).length > 0 ? errors : null;
  };
}

const isEmpty = (value: unknown) => value === null || value === undefined || (Array.isArray(value) && value.length === 0);

/** The value for the API; one that no field enters here stays as the API gave it. */
function valueOf(input: SetInput | null, value: unknown): unknown {
  return apiValue(input === 'priority' ? 'select' : input, value);
}

/** The value a field starts with in the form. */
export function startValue(input: SetInput | null, value?: unknown): unknown {
  return formValue(input === 'priority' ? 'select' : input, value);
}

const named = (ids: readonly string[] | undefined, among: readonly NamedRef[] | undefined): NamedRef[] =>
  (ids ?? []).map((id) => among?.find((ref) => ref.id === id) ?? { id, name: '' });

/** The form of an action, as the API returned it or a new one. */
export function actionForm(action: AutomationAction | null, ground: Ground): ActionForm {
  const { fields, references } = ground;
  const text = (value: string | null | undefined, max: number) =>
    new FormControl(value ?? '', { nonNullable: true, validators: Validators.maxLength(max) });
  const input = setInput(action?.field, fields);
  return new FormGroup<ActionControls>(
    {
      kind: new FormControl(action?.kind ?? 'set_field', { nonNullable: true }),
      field: new FormControl(action?.field ?? null),
      dateAs: new FormControl(action && action.inDays == null ? 'value' : 'in_days', { nonNullable: true }),
      value: new FormControl<unknown>(startValue(input, action?.value)),
      inDays: new FormControl(action?.inDays ?? null),
      statusId: new FormControl(action?.statusId ?? null),
      assignTo: new FormControl(action?.assignTo ?? 'reporter', { nonNullable: true }),
      member: new FormControl(action?.accountId ? named([action.accountId], references?.members)[0] : null),
      text: text(action?.text, TEXT_MAX),
      public: new FormControl(action?.public ?? false, { nonNullable: true }),
      typeId: new FormControl(action?.typeId ?? null),
      place: new FormControl(action?.place ?? 'under', { nonNullable: true }),
      summary: text(action?.summary, SUMMARY_MAX),
      description: text(action?.description, TEXT_MAX),
      kinds: new FormControl([...(action?.recipients?.recipientKinds ?? [])], { nonNullable: true }),
      roleIds: new FormControl([...(action?.recipients?.roleIds ?? [])], { nonNullable: true }),
      groups: new FormControl(named(action?.recipients?.groupIds, references?.groups), { nonNullable: true }),
      members: new FormControl(named(action?.recipients?.accountIds, references?.members), { nonNullable: true }),
      message: text(action?.message, MESSAGE_MAX),
    },
    { validators: actionErrors(fields) },
  );
}

/** The form of a rule, or of a new one with its first action. */
export function automationForm(rule: Automation | null, ground: Ground): AutomationForm {
  const trigger = rule?.trigger;
  const form: AutomationForm = new FormGroup<AutomationControls>({
    name: translationsForm(rule?.nameTranslations ?? {}, { maxLength: NAME_MAX }),
    trigger: new FormGroup<TriggerControls>(
      {
        kind: new FormControl(trigger?.kind ?? 'created', { nonNullable: true }),
        fields: new FormControl([...(trigger?.fields ?? [])], { nonNullable: true }),
        statusIds: new FormControl([...(trigger?.statusIds ?? [])], { nonNullable: true }),
        frequency: new FormControl(trigger?.frequency ?? 'daily', { nonNullable: true }),
        weekdays: new FormControl([...(trigger?.weekdays ?? [1])], { nonNullable: true }),
        day: new FormControl(trigger?.day ?? 1),
        time: new FormControl(trigger?.time ?? '08:00', { nonNullable: true }),
      },
      { validators: triggerErrors },
    ),
    condition: new FormControl(rule?.condition ?? '', {
      nonNullable: true,
      validators: [
        Validators.maxLength(TEXT_MAX),
        // A schedule chooses its tickets with it.
        (control: AbstractControl<string>) =>
          control.parent?.get('trigger.kind')?.value === 'scheduled' && blank(control.value) ? { required: true } : null,
      ],
    }),
    actions: new FormArray((rule ? rule.actions : [null]).map((action) => actionForm(action, ground))),
  });
  form.controls.condition.updateValueAndValidity();
  return form;
}

/** Only the properties its kind takes. */
function triggerValue(form: TriggerForm): AutomationTrigger {
  const trigger = form.getRawValue();
  switch (trigger.kind) {
    case 'field_changed':
      return { kind: trigger.kind, fields: trigger.fields };
    case 'transitioned':
      return { kind: trigger.kind, statusIds: trigger.statusIds };
    case 'scheduled':
      return {
        kind: trigger.kind,
        frequency: trigger.frequency,
        time: trigger.time.slice(0, 5),
        ...(trigger.frequency === 'weekly' ? { weekdays: [...trigger.weekdays].sort((a, b) => a - b) } : {}),
        ...(trigger.frequency === 'monthly' ? { day: trigger.day } : {}),
      };
    default:
      return { kind: trigger.kind };
  }
}

/** Only the properties its kind takes. */
function actionValue(form: ActionForm, fields: readonly ConfigField[]): AutomationAction {
  const action = form.getRawValue();
  const { kind } = action;
  switch (kind) {
    case 'set_field': {
      const input = setInput(action.field, fields);
      if (input === 'date' && action.dateAs === 'in_days') return { kind, field: action.field, inDays: action.inDays };
      return { kind, field: action.field, value: valueOf(input, action.value) };
    }
    case 'clear_field':
      return { kind, field: action.field };
    case 'transition':
      return { kind, statusId: action.statusId };
    case 'assign':
      return { kind, assignTo: action.assignTo, ...(action.assignTo === 'member' ? { accountId: action.member?.id ?? null } : {}) };
    case 'comment':
      return { kind, text: action.text.trim(), public: action.public };
    case 'create_ticket':
      return {
        kind,
        typeId: action.typeId,
        place: action.place,
        summary: action.summary.trim(),
        ...(blank(action.description) ? {} : { description: action.description.trim() }),
      };
    case 'notify':
      return {
        kind,
        recipients: {
          recipientKinds: action.kinds,
          roleIds: action.roleIds,
          groupIds: action.groups.map((g) => g.id),
          accountIds: action.members.map((m) => m.id),
        },
        message: action.message.trim(),
      };
  }
}

/** The rule for the API. */
export function automationValue(form: AutomationForm, fields: readonly ConfigField[]): AutomationBody {
  return {
    nameTranslations: translationsValue(form.controls.name),
    trigger: triggerValue(form.controls.trigger),
    condition: form.controls.condition.value.trim(),
    actions: form.controls.actions.controls.map((action) => actionValue(action, fields)),
  };
}

/** Moves the action at `from` to `to`: they run in their order. */
export function moveAction(actions: FormArray<ActionForm>, from: number, to: number): void {
  if (from === to || to < 0 || to >= actions.length) return;
  const controls = [...actions.controls];
  moveItemInArray(controls, from, to);
  actions.clear({ emitEvent: false });
  for (const control of controls) actions.push(control, { emitEvent: false });
  actions.updateValueAndValidity();
  actions.markAsDirty();
}

/** Forgets the errors of the API, which hold until the next try. */
export function revalidate(control: AbstractControl): void {
  if (control instanceof FormGroup || control instanceof FormArray) Object.values(control.controls).forEach(revalidate);
  control.updateValueAndValidity({ emitEvent: false });
}

// --- Errors -----------------------------------------------------------------

/** The controls whose name is not the API's. */
const ACTION_CONTROLS: Partial<Record<string, ActionControlName>> = {
  accountId: 'member',
  recipients: 'kinds',
  'recipients.recipientKinds': 'kinds',
  'recipients.roleIds': 'roleIds',
  'recipients.groupIds': 'groups',
  'recipients.accountIds': 'members',
};

function controlAt(form: AutomationForm, path: string): AbstractControl | null {
  const language = translationLanguage(path, 'nameTranslations');
  if (language) return form.controls.name.controls[language];
  if (path === 'condition') return form.controls.condition;
  // `trigger.fields[1]`: the list as a whole.
  const trigger = /^trigger\.(\w+)/.exec(path);
  if (trigger) return form.controls.trigger.get(trigger[1]);
  const action = /^actions\[(\d+)\]\.([\w.]+)/.exec(path);
  if (!action || Number(action[1]) >= form.controls.actions.length) return null;
  return form.controls.actions.at(Number(action[1])).get(ACTION_CONTROLS[action[2]] ?? action[2]);
}

/**
 * Puts `errors` on what they name (`actions[0].statusId`), as
 * `{ api: translationKey }`; returns those that found no place.
 */
export function placeProblems(form: AutomationForm, errors: readonly AutomationRuleProblem[]): AutomationRuleProblem[] {
  return errors.filter((error) => {
    const control = controlAt(form, error.field);
    if (!control) return true;
    control.setErrors({ api: fieldErrorTranslationKey(error.code) });
    control.markAsTouched();
    return false;
  });
}

/** What is wrong with the control `name` of `form` once it was touched, as a translation key. */
export function problemOf(form: AbstractControl, name: string): string | null {
  const control = form.get(name);
  if (!control?.touched) return null;
  const code = form.getError(name) as string | null;
  return problemOfControl(control) ?? (code && fieldErrorTranslationKey(code));
}

/** What is wrong with `control`, as a translation key. */
export function problemOfControl(control: AbstractControl): string | null {
  const api = control.getError('api') as string | null;
  if (api) return api;
  if (control.hasError('required')) return 'errors.field.required';
  return control.hasError('maxlength') ? 'errors.field.too_long' : null;
}

// --- In words ---------------------------------------------------------------

/** What the words need of the page. */
export interface Words extends Ground {
  readonly t: (key: string, params?: Record<string, string>) => string;
  readonly label: (labels: Translations) => string;
  /** A planning date, in the user's locale. */
  readonly date: (date: string) => string;
  /** From Monday to Sunday. */
  readonly weekdays: readonly string[];
  /**
   * The name of a value of an external source: null while it is read, empty
   * once it is gone for good.
   */
  readonly sourceValue?: (sourceId: string, id: string) => string | null;
}

const W = 'config.automations.words.';

/** The name of a field in a rule (`dueDate`, `fields.{id}`). */
export function fieldWord(name: string | null | undefined, words: Words): string {
  if (SYSTEM_FIELDS.some((f) => f === name)) return words.t(`config.automations.fields.${name}`);
  const field = customField(name, words.fields);
  if (field) return words.label(field.labelTranslations);
  return name && !name.startsWith(CUSTOM) ? name : words.t(W + 'missing');
}

function statusWord(id: string | null | undefined, words: Words): string {
  const status = words.workflows.flatMap((w) => w.statuses).find((s) => s.id === id);
  return status ? words.label(status.labelTranslations) : words.t(W + 'missing');
}

/** What starts a rule. */
export function triggerWords(trigger: AutomationTrigger, words: Words): string {
  const { t } = words;
  switch (trigger.kind) {
    case 'field_changed':
      return trigger.fields?.length
        ? t(W + 'fieldsChanged', { fields: trigger.fields.map((f) => fieldWord(f, words)).join(', ') })
        : t(W + 'anyFieldChanged');
    case 'transitioned':
      return trigger.statusIds?.length
        ? t(W + 'statusReached', { statuses: trigger.statusIds.map((s) => statusWord(s, words)).join(', ') })
        : t(W + 'anyStatusReached');
    case 'scheduled': {
      const params = {
        time: trigger.time ?? '',
        days: (trigger.weekdays ?? []).map((day) => words.weekdays[day - 1] ?? '').join(', '),
        day: String(trigger.day ?? ''),
      };
      return t(W + (trigger.frequency ?? 'daily'), params);
    }
    default:
      return t(`config.automations.triggers.${trigger.kind}`);
  }
}

/** The value a rule gives, when it is short enough to be said. */
function valueWord(action: AutomationAction, words: Words): string | null {
  const { t } = words;
  const days = action.inDays;
  if (days != null) return days === 0 ? t(W + 'dayOfRun') : t(W + (days > 0 ? 'daysAfter' : 'daysBefore'), { count: String(Math.abs(days)) });
  const { value } = action as { value?: unknown };
  const input = setInput(action.field, words.fields);
  switch (input) {
    case 'priority':
      return PRIORITIES.some((p) => p === value) ? t(`priority.${String(value)}`) : null;
    case 'date':
      return typeof value === 'string' ? words.date(value) : null;
    case 'checkbox':
      return t(value === true ? W + 'ticked' : W + 'notTicked');
    case 'select':
    case 'multi': {
      const options = customField(action.field, words.fields)?.options;
      const ids: unknown[] = Array.isArray(value) ? value : [value];
      const source = options?.sourceId;
      if (source) return ids.map((id) => (words.sourceValue?.(source, String(id)) ?? '…') || t(W + 'missing')).join(', ');
      const values = options?.values ?? [];
      const labels = ids.map((id) => values.find((v) => v.id === id));
      return labels.map((v) => (v ? words.label(v.labelTranslations) : t(W + 'missing'))).join(', ');
    }
    case 'labels':
      return Array.isArray(value) ? value.join(', ') : null;
    case 'text':
    case 'number':
      return String(value);
    default:
      return null;
  }
}

/** What an action does. */
export function actionWords(action: AutomationAction, words: Words): string {
  const { t } = words;
  switch (action.kind) {
    case 'set_field': {
      const field = fieldWord(action.field, words);
      const value = valueWord(action, words);
      return value === null ? t(W + 'sets', { field }) : t(W + 'setsTo', { field, value });
    }
    case 'clear_field':
      return t(W + 'clears', { field: fieldWord(action.field, words) });
    case 'transition':
      return t(W + 'moves', { status: statusWord(action.statusId, words) });
    case 'assign':
      return action.assignTo === 'member'
        ? t(W + 'assigns', { name: named([action.accountId ?? ''], words.references?.members)[0].name || t(W + 'missing') })
        : t(`${W}assignsTo.${action.assignTo ?? 'nobody'}`);
    case 'comment':
      return t(action.public ? W + 'commentsPublicly' : W + 'comments');
    case 'create_ticket': {
      const type = words.types.find((candidate) => candidate.id === action.typeId);
      return t(W + 'creates', { type: type ? words.label(type.labelTranslations) : t(W + 'missing') });
    }
    case 'notify': {
      const recipients = recipientsOf(action.recipients ?? {}, words.references, words.label);
      return t(W + 'notifies', { names: recipients.map((r) => (r.key ? t(r.key) : (r.name ?? t(W + 'missing')))).join(', ') });
    }
  }
}

/** What an action of a run did, or would do. */
export function doneWords(done: AutomationActionDone, words: Words): string {
  const action = words.t(`config.automations.actionKinds.${done.kind}`);
  if (done.issueKey) return words.t(W + 'created', { action, ticket: done.issueKey });
  return done.changed ? action : words.t(W + 'alreadySo', { action });
}

const REASONS = [
  'condition_invalid',
  'no_author',
  'no_transition',
  'condition_not_met',
  'assigns_taker',
  'validation_failed',
  'workflow_invalid',
];

/** Why a rule did nothing, then the details: what a transition asks, the fields at fault. */
export function failureWords(failure: AutomationFailure, words: Words): { reason: string; details: string[] } {
  const code = REASONS.includes(failure.code) ? failure.code : 'unexpected';
  const text = words.t(`config.automations.reasons.${code}`);
  return {
    reason: failure.action === null ? text : words.t(W + 'actionFailed', { position: String(failure.action + 1), reason: text }),
    details: [
      ...failure.conditions,
      ...failure.errors.map((e) => words.t(W + 'fieldError', { field: fieldWord(e.field, words), error: words.t(fieldErrorTranslationKey(e.code)) })),
    ],
  };
}
