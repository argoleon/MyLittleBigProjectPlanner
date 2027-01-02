import {
  ConditionGroup,
  ConditionKind,
  ConditionMode,
  ConditionOperator,
  ConditionPerson,
  ConditionQuantifier,
  ConfigField,
  FieldKind,
  FieldValue,
  IssueRelation,
  NamedRef,
  TransitionCondition,
  TransitionConditions,
  TransitionRuleReferences,
  Translations,
  WorkflowCategory,
} from 'ui';

/**
 * The conditions of a transition as its dialog edits them (P02-US02):
 * nested groups, all of which or one of which must hold, and what they say
 * in words. The drafts are immutable: each change gives a new group.
 */

/** Most conditions and groups of a transition, all levels together (as the API). */
export const MAX_CONDITIONS = 50;
/** Deepest group, the first one being at level 1. */
export const MAX_DEPTH = 5;

/** The kinds of condition, in the order they are offered; groups are added apart. */
export const CONDITION_KINDS = ['field', 'assignee', 'reporter', 'roles', 'groups', 'subtasks', 'links'] as const satisfies readonly ConditionKind[];

export const PERSONS: readonly ConditionPerson[] = ['current_user', 'not_current_user', 'member', 'somebody', 'nobody'];
export const QUANTIFIERS: readonly ConditionQuantifier[] = ['all', 'any', 'none'];
export const CATEGORIES: readonly WorkflowCategory[] = ['todo', 'in_progress', 'done'];
export const RELATIONS: readonly IssueRelation[] = [
  'blocked_by',
  'blocks',
  'depends_on',
  'required_by',
  'duplicates',
  'duplicated_by',
  'relates_to',
];

interface Draft {
  /** To tell it from its siblings while it is edited. */
  readonly uid: number;
}

/** A group being edited. */
export interface GroupDraft extends Draft {
  readonly kind: 'group';
  readonly mode: ConditionMode;
  readonly items: readonly ItemDraft[];
}

/** A condition being edited: what every kind may need, of which it sends its own. */
export interface TestDraft extends Draft {
  readonly kind: (typeof CONDITION_KINDS)[number];
  readonly roleIds: readonly string[];
  readonly groups: readonly NamedRef[];
  readonly person: ConditionPerson;
  readonly member: NamedRef | null;
  readonly fieldId: string | null;
  readonly operator: ConditionOperator | null;
  /** As it is entered: see {@link conditionInput}. */
  readonly value: unknown;
  readonly relation: IssueRelation;
  readonly quantifier: ConditionQuantifier;
  readonly statusCategories: readonly WorkflowCategory[];
  /** What the API said of it: a translation key. */
  readonly error?: string;
}

export type ItemDraft = GroupDraft | TestDraft;

let uids = 0;

export function newGroup(mode: ConditionMode = 'all', items: readonly ItemDraft[] = []): GroupDraft {
  return { uid: ++uids, kind: 'group', mode, items };
}

export function newTest(kind: TestDraft['kind'] = 'field'): TestDraft {
  return {
    uid: ++uids,
    kind,
    roleIds: [],
    groups: [],
    person: 'current_user',
    member: null,
    fieldId: null,
    operator: null,
    value: null,
    relation: 'blocked_by',
    quantifier: 'all',
    statusCategories: ['done'],
  };
}

// --- Fields ------------------------------------------------------------------

/** How the value a field is compared with is entered. */
export type ConditionInput = 'text' | 'number' | 'date' | 'date_time' | 'checkbox' | 'select' | 'member' | 'group';

const INPUTS: Partial<Record<FieldKind, ConditionInput>> = {
  short_text: 'text',
  rich_text: 'text',
  url: 'text',
  labels: 'text',
  number: 'number',
  date: 'date',
  date_time: 'date_time',
  checkbox: 'checkbox',
  single_select: 'select',
  multi_select: 'select',
  cascading_select: 'select',
  user: 'member',
  group: 'group',
};

const FILLED: readonly ConditionOperator[] = ['is_not_empty', 'is_empty'];
const EQUAL: readonly ConditionOperator[] = ['equals', 'not_equals'];
const HOLD: readonly ConditionOperator[] = ['contains', 'not_contains'];
const ORDER: readonly ConditionOperator[] = ['less_than', 'at_most', 'greater_than', 'at_least'];

/** The ways the value of `field` can be compared. */
export function operatorsOf(field: ConfigField | undefined): readonly ConditionOperator[] {
  switch (field?.kind) {
    case undefined:
      return [];
    case 'checkbox':
      return ['equals'];
    case 'number':
    case 'date':
    case 'date_time':
      return [...EQUAL, ...ORDER, ...FILLED];
    case 'short_text':
    case 'url':
      return [...EQUAL, ...HOLD, ...FILLED];
    case 'single_select':
    case 'group':
      return [...EQUAL, ...FILLED];
    case 'user':
      return [...(field.options.multiple ? HOLD : EQUAL), ...FILLED];
    case 'issue_link':
      return FILLED;
    default:
      return [...HOLD, ...FILLED];
  }
}

/** How the value of a condition on `field` is entered; null: it takes none. */
export function conditionInput(field: ConfigField | undefined, operator: ConditionOperator | null): ConditionInput | null {
  if (!field || !operator || FILLED.includes(operator)) return null;
  return INPUTS[field.kind] ?? null;
}

/** The values of a list field, those of the second level after their parent. */
export function listChoices(field: ConfigField | undefined): { value: FieldValue; parent: FieldValue | null }[] {
  return (field?.options.values ?? []).flatMap((value) => [
    { value, parent: null },
    ...(value.children ?? []).map((child) => ({ value: child, parent: value })),
  ]);
}

/** A date and time as the browser's input holds it, in the time zone of the browser. */
function localDateTime(value: unknown): string {
  const at = new Date(String(value));
  if (Number.isNaN(at.getTime())) return '';
  const two = (n: number) => String(n).padStart(2, '0');
  return `${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())}T${two(at.getHours())}:${two(at.getMinutes())}`;
}

// --- To and from the API -------------------------------------------------------

const named = (refs: readonly NamedRef[] | undefined, id: string): NamedRef => refs?.find((r) => r.id === id) ?? { id, name: '' };

function testOf(
  condition: TransitionCondition,
  references: TransitionRuleReferences | null,
  fields: readonly ConfigField[],
): TestDraft {
  const field = fields.find((f) => f.id === condition.fieldId);
  const input = conditionInput(field, condition.operator ?? null);
  const draft = newTest(condition.kind as TestDraft['kind']);
  let value = condition.value ?? null;
  if (input === 'member') value = named(references?.members, String(value));
  if (input === 'group') value = named(references?.groups, String(value));
  if (input === 'date_time') value = localDateTime(value);
  // "Is not ticked" is the other way to say a box is not ticked.
  if (input === 'checkbox' && condition.operator === 'not_equals') value = !value;
  return {
    ...draft,
    roleIds: condition.roleIds ?? [],
    groups: (condition.groupIds ?? []).map((id) => named(references?.groups, id)),
    person: condition.person ?? draft.person,
    member: condition.accountId ? named(references?.members, condition.accountId) : null,
    fieldId: condition.fieldId ?? null,
    operator: input === 'checkbox' ? 'equals' : (condition.operator ?? null),
    value,
    relation: condition.relation ?? draft.relation,
    quantifier: condition.quantifier ?? draft.quantifier,
    statusCategories: condition.statusCategories ?? draft.statusCategories,
  };
}

/** The group of the API as the dialog edits it. */
export function groupDraft(
  group: ConditionGroup,
  references: TransitionRuleReferences | null,
  fields: readonly ConfigField[],
): GroupDraft {
  return newGroup(
    group.mode,
    group.conditions.map((c) => (c.kind === 'group' && c.group ? groupDraft(c.group, references, fields) : testOf(c, references, fields))),
  );
}

/**
 * The group roles and groups convert to, to combine them with more: one of
 * them is enough, as before; without any, an empty group to fill in.
 */
export function groupOfWho(roleIds: readonly string[], groups: readonly NamedRef[]): GroupDraft {
  const who: TestDraft[] = [];
  if (roleIds.length > 0) who.push({ ...newTest('roles'), roleIds });
  if (groups.length > 0) who.push({ ...newTest('groups'), groups });
  if (who.length === 0) return newGroup('all', [newTest()]);
  return newGroup('all', who.length === 1 ? who : [newGroup('any', who)]);
}

function conditionOf(item: ItemDraft, fields: readonly ConfigField[]): TransitionCondition {
  switch (item.kind) {
    case 'group':
      return { kind: 'group', group: conditionGroup(item, fields) };
    case 'roles':
      return { kind: 'roles', roleIds: [...item.roleIds] };
    case 'groups':
      return { kind: 'groups', groupIds: item.groups.map((g) => g.id) };
    case 'assignee':
    case 'reporter':
      return item.person === 'member'
        ? { kind: item.kind, person: 'member', accountId: item.member?.id ?? null }
        : { kind: item.kind, person: item.person };
    case 'field': {
      const input = conditionInput(
        fields.find((f) => f.id === item.fieldId),
        item.operator,
      );
      const condition: TransitionCondition = { kind: 'field', fieldId: item.fieldId, operator: item.operator };
      return input ? { ...condition, value: sent(input, item.value) } : condition;
    }
    case 'subtasks':
      return { kind: 'subtasks', quantifier: item.quantifier, statusCategories: [...item.statusCategories] };
    case 'links':
      return { kind: 'links', relation: item.relation, quantifier: item.quantifier, statusCategories: [...item.statusCategories] };
  }
}

/** The value of a condition for the API; null when nothing is entered. */
function sent(input: ConditionInput, value: unknown): unknown {
  switch (input) {
    case 'checkbox':
      return value === true;
    case 'number':
      return value === null || value === '' ? null : Number(value);
    case 'member':
    case 'group':
      return (value as NamedRef | null)?.id ?? null;
    case 'date_time': {
      const at = new Date(String(value));
      return Number.isNaN(at.getTime()) ? null : at.toISOString();
    }
    default:
      return typeof value === 'string' && value.trim() !== '' ? value.trim() : null;
  }
}

/** The group for the API. */
export function conditionGroup(group: GroupDraft, fields: readonly ConfigField[]): ConditionGroup {
  return { mode: group.mode, conditions: group.items.map((item) => conditionOf(item, fields)) };
}

// --- Checks --------------------------------------------------------------------

/** What `item` misses, as a translation key; null: complete. */
export function missing(item: ItemDraft, fields: readonly ConfigField[]): string | null {
  const text = 'config.workflows.rules.advanced.missing.';
  switch (item.kind) {
    case 'group':
      return item.items.length === 0 ? `${text}conditions` : null;
    case 'roles':
      return item.roleIds.length === 0 ? `${text}roles` : null;
    case 'groups':
      return item.groups.length === 0 ? `${text}groups` : null;
    case 'assignee':
    case 'reporter':
      return item.person === 'member' && !item.member ? `${text}member` : null;
    case 'field': {
      const field = fields.find((f) => f.id === item.fieldId);
      if (!field) return `${text}field`;
      if (!item.operator) return `${text}operator`;
      const input = conditionInput(field, item.operator);
      return input && sent(input, item.value) === null ? `${text}value` : null;
    }
    case 'subtasks':
    case 'links':
      return item.statusCategories.length === 0 ? `${text}statuses` : null;
  }
}

/** Whether every condition of `group` is complete, and every group inside it holds some. */
export function complete(group: GroupDraft, fields: readonly ConfigField[]): boolean {
  return group.items.every((item) => missing(item, fields) === null && (item.kind !== 'group' || complete(item, fields)));
}

/** The conditions and groups inside `group`, all levels together. */
export function countOf(group: GroupDraft): number {
  return group.items.reduce((count, item) => count + 1 + (item.kind === 'group' ? countOf(item) : 0), 0);
}

/**
 * `group` with the error of the API on the condition its path names
 * (`conditions[1].group.conditions[0].value`); null when it names none.
 */
export function withError(group: GroupDraft, path: string, error: string): GroupDraft | null {
  const match = /^conditions\[(\d+)\]\.(.*)$/.exec(path);
  const at = Number(match?.[1]);
  const item = match ? group.items[at] : undefined;
  if (!match || !item) return null;
  const changed = item.kind === 'group' ? withError(item, match[2].replace(/^group\./, ''), error) : { ...item, error };
  return changed && { ...group, items: group.items.map((i, index) => (index === at ? changed : i)) };
}

// --- In words --------------------------------------------------------------------

/** What the words of a condition need: translations and names. */
export interface Words {
  readonly t: (key: string, params?: Record<string, string>) => string;
  readonly label: (translations: Translations) => string;
  readonly fields: readonly ConfigField[];
  /** The label of a role; undefined: deleted. */
  readonly role: (id: string) => string | undefined;
  /**
   * The name of a value of an external source: null while it is read, empty
   * once it is gone for good.
   */
  readonly sourceValue?: (sourceId: string, id: string) => string | null;
}

const SUMMARY = 'config.workflows.rules.advanced.summary.';

/** What `group` asks: one text per thing that must hold; a single one when one of several is enough. */
export function groupTexts(group: GroupDraft, words: Words): string[] {
  if (group.mode === 'all') return group.items.map((item) => itemText(item, words)).filter((text) => text !== '');
  const text = itemText(group, words);
  return text ? [text] : [];
}

function itemText(item: ItemDraft, words: Words): string {
  const { t } = words;
  if (item.kind !== 'group') return missing(item, words.fields) ? '' : testText(item, words);
  const parts = item.items
    .map((inner) => {
      const text = itemText(inner, words);
      return text && inner.kind === 'group' && inner.items.length > 1 ? `(${text})` : text;
    })
    .filter((text) => text !== '');
  return parts.join(t(`${SUMMARY}${item.mode === 'all' ? 'and' : 'or'}`));
}

function testText(test: TestDraft, words: Words): string {
  const { t } = words;
  const deleted = () => t('config.workflows.rules.deleted');
  const one = (names: readonly string[]) => names.join(t(`${SUMMARY}orName`));
  const categories = () => one(test.statusCategories.map((c) => t(`config.workflows.categories.${c}`)));
  switch (test.kind) {
    case 'roles':
      return t(`${SUMMARY}roles`, { names: one(test.roleIds.map((id) => words.role(id) ?? deleted())) });
    case 'groups':
      return t(`${SUMMARY}groups`, { names: one(test.groups.map((g) => g.name || deleted())) });
    case 'assignee':
    case 'reporter':
      return t(`${SUMMARY}${test.kind}.${test.person}`, { name: test.member?.name || deleted() });
    case 'subtasks':
      return t(`${SUMMARY}subtasks.${test.quantifier}`, { statuses: categories() });
    case 'links':
      return t(`${SUMMARY}links.${test.quantifier}`, {
        relation: t(`issue.links.relations.${test.relation}`),
        statuses: categories(),
      });
    case 'field': {
      const field = words.fields.find((f) => f.id === test.fieldId);
      const input = conditionInput(field, test.operator);
      const name = field ? words.label(field.labelTranslations) : deleted();
      if (input === 'checkbox') return t(`${SUMMARY}field.${test.value === true ? 'ticked' : 'not_ticked'}`, { name });
      const inTime = (input === 'date' || input === 'date_time') && ORDER.includes(test.operator!) ? 'time.' : '';
      return t(`${SUMMARY}field.${inTime}${test.operator}`, { name, value: valueText(test, field, input, words) || deleted() });
    }
  }
}

function valueText(test: TestDraft, field: ConfigField | undefined, input: ConditionInput | null, words: Words): string {
  switch (input) {
    case null:
      return '-';
    case 'member':
    case 'group':
      return (test.value as NamedRef | null)?.name ?? '';
    case 'select': {
      const source = field?.options.sourceId;
      if (source) return words.sourceValue?.(source, String(test.value)) ?? '…';
      const choice = listChoices(field).find((c) => c.value.id === test.value);
      return choice ? words.label(choice.value.labelTranslations) : '';
    }
    case 'date_time':
      return String(test.value).replace('T', ' ');
    default:
      return String(test.value ?? '');
  }
}

/** What the conditions of a transition ask beyond its roles and groups, in words; empty: nothing more. */
export function conditionTexts(
  conditions: TransitionConditions | undefined,
  references: TransitionRuleReferences | null,
  words: Words,
): string[] {
  return conditions?.group ? groupTexts(groupDraft(conditions.group, references, words.fields), words) : [];
}
