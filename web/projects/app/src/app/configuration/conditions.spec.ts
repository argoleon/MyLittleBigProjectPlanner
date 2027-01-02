/**
 * Tests of the conditions of a transition as they are edited (P02-US02):
 * to and from the API without loss, the roles and groups of before, what
 * each kind misses, the errors of the API on the one they name, and the
 * words of the summary.
 */
import { ConditionGroup, ConfigField, FieldKind, TransitionRuleReferences } from 'ui';

import {
  GroupDraft,
  TestDraft,
  complete,
  conditionGroup,
  conditionInput,
  conditionTexts,
  countOf,
  groupDraft,
  groupOfWho,
  missing,
  newGroup,
  newTest,
  operatorsOf,
  withError,
  Words,
} from './conditions';

const field = (id: string, label: string, kind: FieldKind, options = {}) =>
  ({ id, key: id, label, labelTranslations: { en: label }, kind, options }) as unknown as ConfigField;

const FIELDS = [
  field('f-risk', 'Risk', 'number'),
  field('f-due', 'Delivery', 'date'),
  field('f-at', 'Starts', 'date_time'),
  field('f-ok', 'Approved', 'checkbox'),
  field('f-app', 'Application', 'single_select', {
    values: [{ id: 'v1', label: 'Mail', labelTranslations: { en: 'Mail' }, active: true, published: true, children: [] }],
  }),
  field('f-who', 'Reviewer', 'user'),
  field('f-team', 'Team', 'group'),
];

const REFERENCES: TransitionRuleReferences = {
  roles: [{ id: 'r1', label: 'Reviewer', labelTranslations: { en: 'Reviewer' } }],
  groups: [{ id: 'g1', name: 'Quality' }],
  members: [{ id: 'm1', name: 'Bob Martin' }],
};

/** One condition of each kind, in two levels. */
const EVERY: ConditionGroup = {
  mode: 'all',
  conditions: [
    { kind: 'roles', roleIds: ['r1'] },
    { kind: 'groups', groupIds: ['g1'] },
    { kind: 'assignee', person: 'member', accountId: 'm1' },
    { kind: 'reporter', person: 'not_current_user' },
    { kind: 'field', fieldId: 'f-risk', operator: 'at_least', value: 2.5 },
    { kind: 'field', fieldId: 'f-due', operator: 'less_than', value: '2027-02-01' },
    { kind: 'field', fieldId: 'f-at', operator: 'greater_than', value: '2027-02-01T08:30:00.000Z' },
    { kind: 'field', fieldId: 'f-ok', operator: 'equals', value: false },
    { kind: 'field', fieldId: 'f-app', operator: 'not_equals', value: 'v1' },
    { kind: 'field', fieldId: 'f-who', operator: 'equals', value: 'm1' },
    { kind: 'field', fieldId: 'f-team', operator: 'is_not_empty' },
    {
      kind: 'group',
      group: {
        mode: 'any',
        conditions: [
          { kind: 'subtasks', quantifier: 'all', statusCategories: ['done'] },
          { kind: 'links', relation: 'blocked_by', quantifier: 'none', statusCategories: ['todo', 'in_progress'] },
        ],
      },
    },
  ],
};

/** The words by their last names and what they are given. */
const WORDS: Words = {
  t: (name, params) => {
    const last = name.replace('config.workflows.rules.advanced.summary.', '').replace('config.workflows.categories.', '');
    if (last === 'and') return ' AND ';
    if (last === 'or') return ' OR ';
    if (last === 'orName') return '/';
    return [last, ...Object.values(params ?? {})].join(' ');
  },
  label: (labels) => labels['en'] ?? '',
  fields: FIELDS,
  role: (id) => REFERENCES.roles.find((r) => r.id === id)?.label ?? undefined,
};

describe('the conditions of a transition', () => {
  it('reads and sends back every kind, nested, without loss', () => {
    const draft = groupDraft(EVERY, REFERENCES, FIELDS);
    expect(complete(draft, FIELDS)).toBe(true);
    expect(countOf(draft)).toBe(14);
    expect(conditionGroup(draft, FIELDS)).toEqual(EVERY);
  });

  it('reads "is not" of a box as its contrary, the one way it is edited', () => {
    const draft = groupDraft({ mode: 'all', conditions: [{ kind: 'field', fieldId: 'f-ok', operator: 'not_equals', value: true }] }, null, FIELDS);
    expect(conditionGroup(draft, FIELDS).conditions).toEqual([{ kind: 'field', fieldId: 'f-ok', operator: 'equals', value: false }]);
  });

  it('combines the roles and groups of before: one of them stays enough', () => {
    const sent = (group: GroupDraft) => conditionGroup(group, FIELDS);
    expect(sent(groupOfWho(['r1'], []))).toEqual({ mode: 'all', conditions: [{ kind: 'roles', roleIds: ['r1'] }] });
    expect(sent(groupOfWho(['r1'], [{ id: 'g1', name: 'Quality' }]))).toEqual({
      mode: 'all',
      conditions: [
        {
          kind: 'group',
          group: {
            mode: 'any',
            conditions: [
              { kind: 'roles', roleIds: ['r1'] },
              { kind: 'groups', groupIds: ['g1'] },
            ],
          },
        },
      ],
    });
    // Nobody chosen: a first condition to fill in.
    expect(groupOfWho([], []).items.map((i) => i.kind)).toEqual(['field']);
  });

  it('says what each kind misses', () => {
    const what = (kind: TestDraft['kind'], changes: Partial<TestDraft> = {}) => missing({ ...newTest(kind), ...changes }, FIELDS)?.split('.').at(-1);
    expect(what('roles')).toBe('roles');
    expect(what('groups')).toBe('groups');
    expect(what('assignee')).toBeUndefined();
    expect(what('assignee', { person: 'member' })).toBe('member');
    expect(what('field')).toBe('field');
    expect(what('field', { fieldId: 'f-risk' })).toBe('operator');
    expect(what('field', { fieldId: 'f-risk', operator: 'equals', value: '' })).toBe('value');
    expect(what('field', { fieldId: 'f-risk', operator: 'equals', value: '0' })).toBeUndefined();
    expect(what('field', { fieldId: 'f-risk', operator: 'is_empty' })).toBeUndefined();
    expect(what('field', { fieldId: 'f-at', operator: 'less_than', value: 'soon' })).toBe('value');
    expect(what('links', { statusCategories: [] })).toBe('statuses');
    expect(missing(newGroup(), FIELDS)?.split('.').at(-1)).toBe('conditions');
    // The first group may be empty: nothing is asked. One inside it may not.
    expect(complete(newGroup(), FIELDS)).toBe(true);
    expect(complete(newGroup('all', [newGroup()]), FIELDS)).toBe(false);
  });

  it('compares a field as its type allows', () => {
    expect(operatorsOf(undefined)).toEqual([]);
    expect(operatorsOf(FIELDS[3])).toEqual(['equals']);
    expect(operatorsOf(field('x', 'X', 'labels'))).toEqual(['contains', 'not_contains', 'is_not_empty', 'is_empty']);
    expect(operatorsOf(field('x', 'X', 'user', { multiple: true }))).toContain('contains');
    expect(operatorsOf(field('x', 'X', 'user'))).not.toContain('contains');
    expect(operatorsOf(field('x', 'X', 'issue_link'))).toEqual(['is_not_empty', 'is_empty']);
    expect(conditionInput(FIELDS[1], 'is_empty')).toBeNull();
    expect(conditionInput(FIELDS[5], 'equals')).toBe('member');
  });

  it('puts an error of the API on the condition its path names', () => {
    const draft = groupDraft(EVERY, REFERENCES, FIELDS);
    const marked = withError(draft, 'conditions[11].group.conditions[1].relation', 'nope');
    const inner = marked?.items[11] as GroupDraft;
    expect((inner.items[1] as TestDraft).error).toBe('nope');
    expect((inner.items[0] as TestDraft).error).toBeUndefined();
    expect(withError(draft, 'conditions[40].value', 'nope')).toBeNull();
    expect(withError(draft, 'conditions', 'nope')).toBeNull();
  });

  it('says in words what is asked, one text per thing that must hold', () => {
    const texts = conditionTexts({ roleIds: [], groupIds: [], group: EVERY }, REFERENCES, WORDS);
    expect(texts.length).toBe(12);
    expect(texts[0]).toBe('roles Reviewer');
    expect(texts[2]).toBe('assignee.member Bob Martin');
    expect(texts[4]).toBe('field.at_least Risk 2.5');
    expect(texts[5]).toBe('field.time.less_than Delivery 2027-02-01');
    expect(texts[7]).toBe('field.not_ticked Approved');
    expect(texts[8]).toBe('field.not_equals Application Mail');
    expect(texts[11]).toBe('subtasks.all done OR links.none issue.links.relations.blocked_by todo/in_progress');
    // One of several is enough: a single text, the groups inside in brackets.
    const any: ConditionGroup = { mode: 'any', conditions: [{ kind: 'roles', roleIds: ['gone'] }, { kind: 'group', group: { mode: 'all', conditions: EVERY.conditions.slice(0, 2) } }] };
    expect(conditionTexts({ group: any }, REFERENCES, WORDS)).toEqual([
      'roles config.workflows.rules.deleted OR (roles Reviewer AND groups Quality)',
    ]);
    expect(conditionTexts({ roleIds: ['r1'], groupIds: [] }, REFERENCES, WORDS)).toEqual([]);
  });
});
