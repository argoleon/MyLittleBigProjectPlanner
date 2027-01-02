/**
 * Tests of the Automations tab of a configuration (P02-US03): the form of a
 * rule and what it sends, where the errors of the API go, what a rule says
 * in words; then the tab in the configuration page with the API mocked at
 * the HTTP level and the real translations: the list, the editor, the
 * switch, a rule tried on a ticket, the log, and accessibility.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { MatDialog } from '@angular/material/dialog';
import { provideRouter, withComponentInputBinding } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import {
  AuthService,
  Automation,
  AutomationAction,
  AutomationList,
  AutomationRun,
  ConfigField,
  FieldKind,
  IssueType,
  ProjectConfig,
  TransitionRuleReferences,
  Workflow,
  provideApi,
  provideMaterialDefaults,
} from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import {
  Ground,
  Words,
  actionWords,
  automationForm,
  automationValue,
  clearChoices,
  doneWords,
  failureWords,
  moveAction,
  placeProblems,
  problemOf,
  revalidate,
  setChoices,
  setInput,
  statusChoices,
  triggerWords,
} from './automations';
import { AutomationsTab } from './automations-tab';
import { ConfigPage } from './config-page';

const CONFIG: ProjectConfig = {
  id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7a02',
  name: 'Software development',
  nameTranslations: { fr: 'Développement logiciel', en: 'Software development' },
  isDefault: false,
  projectCount: 6,
  published: { number: 2, publishedAt: '2026-11-12T09:00:00Z' },
  draft: null,
  version: 5,
};

const field = (id: string, kind: FieldKind, en: string, options: ConfigField['options'] = {}): ConfigField => ({
  id,
  key: id,
  kind,
  label: en,
  labelTranslations: { fr: en, en },
  options,
  isSystem: false,
  allTypes: true,
  issueTypeIds: [],
  rules: [],
  version: 1,
});

const FIELDS: ConfigField[] = [
  field('f-env', 'single_select', 'Environment', {
    values: [
      { id: 'v1', label: 'Production', labelTranslations: { fr: 'Production', en: 'Production' }, active: true, published: true, children: [] },
      { id: 'v2', label: 'Old', labelTranslations: { fr: 'Ancien', en: 'Old' }, active: false, published: true, children: [] },
    ],
  }),
  field('f-day', 'date', 'Delivery'),
  field('f-who', 'user', 'Reviewer'),
  field('f-tags', 'labels', 'Tags'),
];

const workflow = (id: string, en: string, statuses: [string, string][]): Workflow => ({
  id,
  key: id,
  label: en,
  labelTranslations: { fr: en, en },
  issueTypeIds: [],
  problems: [],
  statuses: statuses.map(([statusId, label]) => ({
    id: statusId,
    key: statusId,
    label,
    labelTranslations: { fr: label, en: label },
    category: 'todo',
    isInitial: false,
    layout: null,
    portalLabel: null,
    portalLabelTranslations: {},
    version: 1,
  })),
  transitions: [],
  version: 1,
});

const WORKFLOWS = [workflow('w1', 'Standard', [['s1', 'To do'], ['s2', 'Done']])];

const type = (id: string, en: string, isSubtask = false): IssueType => ({
  id,
  key: id,
  label: en,
  labelTranslations: { fr: en, en },
  icon: 'task',
  color: 'blue' as IssueType['color'],
  isSubtask,
  isMilestone: false,
  parentIds: [],
  level: 1,
  workflowId: 'w1',
  version: 1,
});

const TYPES = [type('t1', 'Task'), type('t2', 'Sub-task', true)];

const REFERENCES: TransitionRuleReferences = {
  roles: [{ id: 'r1', label: 'Project manager', labelTranslations: { fr: 'Chef de projet', en: 'Project manager' } }],
  groups: [{ id: 'g1', name: 'Quality' }],
  members: [{ id: 'm1', name: 'Bob Martin' }],
};

const GROUND: Ground = { fields: FIELDS, workflows: WORKFLOWS, types: TYPES, references: REFERENCES };

const rule = (id: string, en: string, rest: Partial<Automation> = {}): Automation => ({
  id,
  name: en,
  nameTranslations: { fr: en, en },
  trigger: { kind: 'created' },
  condition: '',
  actions: [{ kind: 'assign', assignTo: 'reporter' }],
  enabled: true,
  problems: [],
  lastRun: null,
  version: 1,
  ...rest,
});

const URGENT = rule('a1', 'Urgent tickets', {
  condition: 'priority = highest',
  actions: [
    { kind: 'set_field', field: 'dueDate', inDays: 7 },
    { kind: 'notify', recipients: { recipientKinds: ['assignee'], groupIds: ['g1'] }, message: '{ticket} is urgent' },
  ],
  lastRun: { at: '2026-11-19T08:00:00Z', status: 'failed' },
  version: 3,
});
const BROKEN = rule('a2', 'Close old tickets', {
  trigger: { kind: 'scheduled', frequency: 'weekly', weekdays: [1, 5], time: '08:00' },
  condition: 'status = todo',
  actions: [{ kind: 'transition', statusId: 's-gone' }],
  problems: [{ field: 'actions[0].statusId', code: 'not_found' }],
});

const RULES: AutomationList = { stage: 'published', items: [URGENT, BROKEN], references: REFERENCES };

const run = (id: string, rest: Partial<AutomationRun> = {}): AutomationRun => ({
  id,
  automationId: 'a1',
  automationName: 'Urgent tickets',
  createdAt: '2026-11-19T08:00:00Z',
  issueKey: 'PLAT-12',
  status: 'done',
  trigger: 'created',
  actions: [
    { kind: 'set_field', changed: false, issueKey: null },
    { kind: 'create_ticket', changed: true, issueKey: 'PLAT-13' },
  ],
  failure: null,
  ...rest,
});

const RUNS: AutomationRun[] = [
  run('n1'),
  run('n2', {
    status: 'failed',
    actions: [],
    failure: { action: 1, code: 'validation_failed', conditions: [], errors: [{ field: 'fields.f-env', code: 'required' }] },
  }),
  run('n3', { status: 'stopped', actions: [], issueKey: null }),
];

const SESSION = {
  account: { id: 'm9', email: 'lucas@acme.example', displayName: 'Lucas Bernard', locale: null, tenantRole: 'configuration_admin' },
  stage: 'complete',
  csrfToken: 'csrf',
  expiresAt: '2026-11-20T09:00:00Z',
};

describe('the form of an automation', () => {
  it('gives back each kind of action as the API wrote it', () => {
    const actions: AutomationAction[] = [
      { kind: 'set_field', field: 'priority', value: 'high' },
      { kind: 'set_field', field: 'dueDate', inDays: -3 },
      { kind: 'set_field', field: 'startDate', value: '2026-12-01' },
      { kind: 'set_field', field: 'fields.f-tags', value: ['one', 'two'] },
      // Its value is only entered through the API: kept.
      { kind: 'set_field', field: 'fields.f-who', value: 'm1' },
      { kind: 'clear_field', field: 'fields.f-env' },
      { kind: 'transition', statusId: 's2' },
      { kind: 'assign', assignTo: 'member', accountId: 'm1' },
      { kind: 'comment', text: 'Hello {ticket}', public: true },
      { kind: 'create_ticket', typeId: 't1', place: 'linked', summary: 'Check {title}', description: 'Please' },
    ];
    const given = rule('a', 'All', { actions });
    const form = automationForm(given, GROUND);
    expect(form.valid).toBe(true);
    expect(automationValue(form, FIELDS)).toEqual({
      nameTranslations: { fr: 'All', en: 'All' },
      trigger: { kind: 'created' },
      condition: '',
      actions,
    });
  });

  it('sends only what the trigger chosen takes', () => {
    const form = automationForm(rule('a', 'R', { trigger: { kind: 'field_changed', fields: ['priority'] } }), GROUND);
    const { trigger } = form.controls;
    expect(automationValue(form, FIELDS).trigger).toEqual({ kind: 'field_changed', fields: ['priority'] });
    trigger.controls.kind.setValue('transitioned');
    expect(automationValue(form, FIELDS).trigger).toEqual({ kind: 'transitioned', statusIds: [] });
    trigger.patchValue({ kind: 'scheduled', frequency: 'weekly', weekdays: [5, 1], time: '07:30' });
    expect(automationValue(form, FIELDS).trigger).toEqual({ kind: 'scheduled', frequency: 'weekly', weekdays: [1, 5], time: '07:30' });
    trigger.patchValue({ frequency: 'monthly', day: 31 });
    expect(automationValue(form, FIELDS).trigger).toEqual({ kind: 'scheduled', frequency: 'monthly', day: 31, time: '07:30' });
  });

  it('says what a schedule misses, and asks it for a condition', () => {
    const form = automationForm(rule('a', 'R'), GROUND);
    const { trigger, condition } = form.controls;
    expect(form.valid).toBe(true);
    trigger.patchValue({ kind: 'scheduled', frequency: 'monthly', day: 32, time: '' });
    revalidate(form);
    form.markAllAsTouched();
    expect(problemOf(trigger, 'day')).toBe('errors.field.out_of_range');
    expect(problemOf(trigger, 'time')).toBe('errors.field.required');
    expect(condition.hasError('required')).toBe(true);
    // What another kind held does not count.
    trigger.controls.kind.setValue('created');
    revalidate(form);
    expect(form.valid).toBe(true);
  });

  it('says what each action misses', () => {
    const form = automationForm(null, GROUND);
    const [action] = form.controls.actions.controls;
    const missing = (change: Parameters<typeof action.patchValue>[0]) => {
      action.patchValue(change);
      return Object.keys(action.errors ?? {});
    };
    expect(missing({})).toEqual(['field']);
    expect(missing({ field: 'dueDate' })).toEqual(['inDays']);
    expect(missing({ inDays: 4000 })).toEqual(['inDays']);
    expect(missing({ inDays: 0 })).toEqual([]);
    expect(missing({ field: 'priority' })).toEqual(['value']);
    expect(missing({ kind: 'transition' })).toEqual(['statusId']);
    expect(missing({ kind: 'assign', assignTo: 'member' })).toEqual(['member']);
    expect(missing({ kind: 'comment', text: ' ' })).toEqual(['text']);
    expect(missing({ kind: 'create_ticket' })).toEqual(['typeId', 'summary']);
    expect(missing({ kind: 'notify' })).toEqual(['kinds', 'message']);
    expect(missing({ roleIds: ['r1'], message: 'Look' })).toEqual([]);
  });

  it('moves an action and stays within the list', () => {
    const form = automationForm(URGENT, GROUND);
    const { actions } = form.controls;
    const kinds = () => actions.controls.map((a) => a.controls.kind.value);
    moveAction(actions, 1, 0);
    expect(kinds()).toEqual(['notify', 'set_field']);
    moveAction(actions, 0, -1);
    moveAction(actions, 1, 2);
    expect(kinds()).toEqual(['notify', 'set_field']);
  });

  it('puts the errors of the API on what they name, until the next try', () => {
    const form = automationForm(URGENT, GROUND);
    const left = placeProblems(form, [
      { field: 'nameTranslations.fr', code: 'too_long' },
      { field: 'trigger.fields[1]', code: 'not_found' },
      { field: 'condition', code: 'current_user' },
      { field: 'actions[0].inDays', code: 'out_of_range' },
      { field: 'actions[1].recipients.groupIds[0]', code: 'not_found' },
      { field: 'actions', code: 'too_many' },
      { field: 'actions[7].text', code: 'required' },
    ]);
    expect(left.map((e) => e.field)).toEqual(['actions', 'actions[7].text']);
    const [first, second] = form.controls.actions.controls;
    expect(problemOf(first, 'inDays')).toBe('errors.field.out_of_range');
    expect(problemOf(second, 'groups')).toBe('errors.field.not_found');
    expect(problemOf(form.controls.trigger, 'fields')).toBe('errors.field.not_found');
    expect(form.controls.condition.getError('api')).toBe('errors.field.current_user');
    expect(form.controls.name.controls.fr.getError('api')).toBe('errors.field.too_long');
    revalidate(form);
    expect(form.valid).toBe(true);
  });

  it('offers what can be set, cleared and reached', () => {
    const ids = (choices: readonly { id: string }[]) => choices.map((c) => c.id);
    expect(ids(setChoices(FIELDS, null))).toEqual(['priority', 'startDate', 'dueDate', 'fields.f-env', 'fields.f-day', 'fields.f-tags']);
    expect(ids(setChoices(FIELDS, 'fields.f-who'))).toContain('fields.f-who');
    expect(ids(clearChoices(FIELDS))).not.toContain('priority');
    expect(setInput('fields.f-day', FIELDS)).toBe('date');
    expect(setInput('fields.f-who', FIELDS)).toBeNull();
    // The workflow is named only when there are several.
    expect(statusChoices(WORKFLOWS)[0].of).toBeUndefined();
    expect(statusChoices([...WORKFLOWS, workflow('w2', 'Bugs', [['s3', 'New']])])[2].of).toEqual({ fr: 'Bugs', en: 'Bugs' });
  });
});

describe('an automation in words', () => {
  const words: Words = {
    ...GROUND,
    t: (name, params) => `${name.replace('config.automations.', '')}${params ? JSON.stringify(params) : ''}`,
    label: (labels) => labels['en'] ?? '',
    date: (date) => `<${date}>`,
    weekdays: ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'],
  };

  it('says what starts it', () => {
    expect(triggerWords({ kind: 'commented' }, words)).toBe('triggers.commented');
    expect(triggerWords({ kind: 'field_changed', fields: [] }, words)).toBe('words.anyFieldChanged');
    expect(triggerWords({ kind: 'field_changed', fields: ['priority', 'fields.f-env', 'fields.gone'] }, words)).toBe(
      'words.fieldsChanged{"fields":"fields.priority, Environment, words.missing"}',
    );
    expect(triggerWords({ kind: 'transitioned', statusIds: ['s2'] }, words)).toBe('words.statusReached{"statuses":"Done"}');
    expect(triggerWords(BROKEN.trigger, words)).toBe('words.weekly{"time":"08:00","days":"Mon, Fri","day":""}');
  });

  it('says what it does, and what was deleted since', () => {
    const say = (action: AutomationAction) => actionWords(action, words);
    expect(say({ kind: 'set_field', field: 'dueDate', inDays: -2 })).toBe('words.setsTo{"field":"fields.dueDate","value":"words.daysBefore{\\"count\\":\\"2\\"}"}');
    expect(say({ kind: 'set_field', field: 'dueDate', value: '2026-12-01' })).toBe('words.setsTo{"field":"fields.dueDate","value":"<2026-12-01>"}');
    expect(say({ kind: 'set_field', field: 'fields.f-env', value: 'v1' })).toBe('words.setsTo{"field":"Environment","value":"Production"}');
    expect(say({ kind: 'set_field', field: 'fields.f-who', value: 'm1' })).toBe('words.sets{"field":"Reviewer"}');
    expect(say({ kind: 'transition', statusId: 'gone' })).toBe('words.moves{"status":"words.missing"}');
    expect(say({ kind: 'assign', assignTo: 'member', accountId: 'm1' })).toBe('words.assigns{"name":"Bob Martin"}');
    expect(say({ kind: 'assign', assignTo: 'nobody' })).toBe('words.assignsTo.nobody');
    expect(say({ kind: 'create_ticket', typeId: 't2' })).toBe('words.creates{"type":"Sub-task"}');
    expect(say(URGENT.actions[1])).toBe('words.notifies{"names":"config.notifications.kinds.assignee, Quality"}');
  });

  it('says what a run did, or why it did nothing', () => {
    expect(doneWords({ kind: 'comment', changed: true, issueKey: null }, words)).toBe('actionKinds.comment');
    expect(doneWords({ kind: 'assign', changed: false, issueKey: null }, words)).toBe('words.alreadySo{"action":"actionKinds.assign"}');
    const failure = { action: null, code: 'condition_invalid', conditions: [], errors: [] };
    expect(failureWords(failure, words)).toEqual({ reason: 'reasons.condition_invalid', details: [] });
    expect(failureWords({ ...failure, action: 0, code: 'condition_not_met', conditions: ['it is assigned'] }, words)).toEqual({
      reason: 'words.actionFailed{"position":"1","reason":"reasons.condition_not_met"}',
      details: ['it is assigned'],
    });
    // A reason this version does not know.
    expect(failureWords({ ...failure, code: 'new_reason' }, words).reason).toBe('reasons.unexpected');
  });
});

describe('AutomationsTab', () => {
  async function openAutomations(list: AutomationList = RULES, runs: AutomationRun[] = RUNS, nextCursor: string | null = null) {
    localStorage.clear();
    TestBed.configureTestingModule({
      providers: [
        provideRouter(
          [{ path: 'admin/configurations/:id', component: ConfigPage, children: [{ path: 'automations', component: AutomationsTab }] }],
          withComponentInputBinding(),
        ),
        provideApi(),
        provideHttpClientTesting(),
        provideI18nTesting(),
        provideMaterialDefaults(),
      ],
    });
    const http = TestBed.inject(HttpTestingController);
    const settle = async () => {
      for (let i = 0; i < 3; i++) {
        await new Promise((resolve) => setTimeout(resolve));
        TestBed.tick();
      }
    };
    const reply = async (match: (url: string, method: string) => boolean, body: object | null, status = 200): Promise<TestRequest> => {
      let request: TestRequest | undefined;
      for (let i = 0; i < 50 && !request; i++) {
        [request] = http.match((r) => match(r.urlWithParams, r.method));
        if (!request) await new Promise((resolve) => setTimeout(resolve, 20));
      }
      if (!request) throw new Error('no matching request');
      request.flush(body, { status, statusText: status < 400 ? 'OK' : 'Error' });
      await settle();
      return request;
    };
    const get = (suffix: string, body: object) => reply((url, method) => url.endsWith(suffix) && method === 'GET', body);
    const rules = async (body: AutomationList) => {
      await get('/automations', body);
      await get('/fields', { stage: 'published', items: FIELDS });
      await get('/workflows', { stage: 'published', items: WORKFLOWS, references: REFERENCES });
      await get('/issue-types', { stage: 'published', items: TYPES });
    };
    const loaded = TestBed.inject(AuthService).load();
    await reply((url) => url === '/api/v1/auth/session', SESSION);
    await loaded;
    const harness = await RouterTestingHarness.create();
    await harness.navigateByUrl(`/admin/configurations/${CONFIG.id}/automations`);
    await reply((url) => url === `/api/v1/project-configs/${CONFIG.id}`, CONFIG);
    await rules(list);
    await reply((url) => url.includes('/automation-runs'), { items: runs, nextCursor });
    const root = () => document.body;
    const tab = () => root().querySelector('app-automations-tab')!;
    const dialog = () => root().querySelector('mat-dialog-container')!;
    const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim();
    const texts = (selector: string, within: Element = tab()) => Array.from(within.querySelectorAll(selector)).map((e) => text(e));
    const click = async (element: Element | null | undefined) => {
      (element as HTMLElement).click();
      await settle();
    };
    const type = async (selector: string, value: string) => {
      const input = dialog().querySelector(selector) as HTMLInputElement;
      input.value = value;
      input.dispatchEvent(new Event('input'));
      await settle();
    };
    const choose = async (select: string, option: string, within: Element = dialog()) => {
      await click(within.querySelector(`${select} .mat-mdc-select-trigger`));
      // The last panel: one closed before may still be leaving.
      const panel = Array.from(root().querySelectorAll('.mat-mdc-select-panel')).at(-1)!;
      await click(Array.from(panel.querySelectorAll('mat-option')).find((o) => text(o) === option));
    };
    return { reply, rules, root, tab, dialog, text, texts, click, type, choose };
  }

  afterEach(() => TestBed.inject(MatDialog).closeAll());

  it('lists the rules in words, what is broken, and their last run', async () => {
    const { tab, text, texts } = await openAutomations();
    const rows = Array.from(tab().querySelectorAll('.switch')).map((s) => s.closest('tr')!);
    expect(text(rows[0].querySelector('.trigger'))).toBe('A ticket is created Only if priority = highest');
    expect(texts('.does li', rows[0])).toEqual(['Sets Due date: day of the run + 7 d', 'Notifies: Assignee, Quality']);
    expect(text(rows[0].querySelector('.last-run .bad'))).toBe('Failed');
    expect(text(rows[1].querySelector('.trigger'))).toBe('Every week at 08:00: Monday, Friday Only if status = todo');
    expect(texts('.does li', rows[1])).toEqual(['Moves to (deleted)']);
    expect(text(rows[1].querySelector('.problem'))).toContain('To fix before publishing');
    expect(text(rows[1].querySelector('.last-run'))).toBe('Not in the last 30 days');
    expect(await axeViolations(tab())).toEqual([]);
  });

  it('creates a rule: what is missing is said, then it is saved in the draft', async () => {
    const { tab, dialog, root, text, texts, click, type, choose, reply, rules } = await openAutomations({ ...RULES, items: [] }, []);
    expect(text(tab().querySelector('ui-empty-state'))).toContain('No automation yet');
    await click(tab().querySelector('button.create'));
    await reply((url) => url.endsWith('/transition-roles'), REFERENCES.roles);
    await click(dialog().querySelector('button.confirm'));
    expect(text(dialog().querySelector('[role="alert"]'))).toContain('Some of the rule is missing');
    expect(texts('app-automation-action .error-hint', dialog())).toEqual(['This field is required.']);

    await type('ui-translatable-input input[lang="fr"]', 'Accueil');
    await type('ui-translatable-input input[lang="en"]', 'Welcome');
    await choose('.action-kind', 'Comment');
    await type('textarea.text', 'Thank you, {ticket} is open.');
    await click(dialog().querySelector('app-automation-action mat-slide-toggle button'));
    await click(dialog().querySelector('button.add-action'));
    expect(dialog().querySelectorAll('.action-item')).toHaveLength(2);
    await choose('.action-item:last-child .action-kind', 'Take a transition');
    await choose('mat-select.status', 'Done');
    expect(await axeViolations(dialog())).toEqual([]);
    // The transition first.
    await click(dialog().querySelector('button[aria-label="Move action 2 up"]'));
    await click(dialog().querySelector('button.confirm'));
    const saved = await reply((url, method) => url.endsWith('/automations') && method === 'POST', rule('a9', 'Welcome'), 201);
    expect(saved.request.headers.get('Idempotency-Key')).toBeTruthy();
    expect(saved.request.body).toEqual({
      nameTranslations: { fr: 'Accueil', en: 'Welcome' },
      trigger: { kind: 'created' },
      condition: '',
      actions: [
        { kind: 'transition', statusId: 's2' },
        { kind: 'comment', text: 'Thank you, {ticket} is open.', public: true },
      ],
    });
    await reply((url) => url === `/api/v1/project-configs/${CONFIG.id}`, { ...CONFIG, draft: { number: 3, changeCount: 1, createdAt: '2026-11-19T08:00:00Z' } });
    await rules({ ...RULES, stage: 'draft', items: [rule('a9', 'Welcome')] });
    expect(text(tab().querySelector('.message.info'))).toBe('“Welcome” saved in the draft.');
    expect(texts('.chip', root())).toContain('edit_noteUnpublished draft · 1 change');
  });

  it('opens a broken rule on its problem, and shows what the API refuses', async () => {
    const { tab, dialog, text, texts, click, choose, reply } = await openAutomations();
    await click(tab().querySelector('button[aria-label="Edit Close old tickets"]'));
    await reply((url) => url.endsWith('/transition-roles'), REFERENCES.roles);
    expect(texts('.error-hint', dialog())).toEqual(['Not found.']);
    await choose('mat-select.status', 'Done');
    expect(texts('.error-hint', dialog())).toEqual([]);
    await click(dialog().querySelector('button.confirm'));
    const sent = await reply(
      (url, method) => url.endsWith('/automations/a2') && method === 'PUT',
      { type: 'about:blank', title: 'Invalid', status: 400, code: 'validation_failed', errors: [{ field: 'condition', code: 'current_user' }] },
      400,
    );
    expect(sent.request.headers.get('If-Match')).toBe('"1"');
    expect(text(dialog().querySelector('#automation-condition-error'))).toBe('currentUser() has no meaning here: nobody runs an automation.');
    expect(dialog().querySelector('app-query-editor textarea')?.getAttribute('aria-invalid')).toBe('true');
    expect(await axeViolations(dialog())).toEqual([]);
  });

  it('switches a rule off at once, and back when it is refused', async () => {
    const { tab, text, click, reply } = await openAutomations();
    const button = () => tab().querySelector('.switch button')!;
    expect(button().getAttribute('aria-checked')).toBe('true');
    await click(button());
    const sent = await reply((url, method) => url.includes('/automations/a1/') && method !== 'GET', null, 204);
    expect(sent.request.body).toEqual({ enabled: false });
    expect(button().getAttribute('aria-checked')).toBe('false');
    expect(text(tab().querySelector('.message.info'))).toBe('“Urgent tickets” is off: it no longer runs.');
    await click(button());
    await reply((url, method) => url.includes('/automations/a1/') && method !== 'GET', { status: 403, code: 'forbidden', title: 'Forbidden' }, 403);
    expect(button().getAttribute('aria-checked')).toBe('false');
    expect(tab().querySelector('.message.error')).not.toBeNull();
  });

  it('deletes a rule once confirmed', async () => {
    const { tab, root, text, click, reply, rules } = await openAutomations();
    await click(tab().querySelector('button[aria-label="Delete Urgent tickets"]'));
    expect(text(root().querySelector('ui-confirm-dialog'))).toContain('To stop it at once, switch it off.');
    await click(Array.from(root().querySelectorAll('ui-confirm-dialog button')).find((b) => text(b) === 'Delete'));
    const sent = await reply((url, method) => url.endsWith('/automations/a1') && method === 'DELETE', null, 204);
    expect(sent.request.headers.get('If-Match')).toBe('"3"');
    await reply((url) => url === `/api/v1/project-configs/${CONFIG.id}`, CONFIG);
    await rules({ ...RULES, items: [BROKEN] });
    expect(tab().querySelectorAll('.switch')).toHaveLength(1);
  });

  it('tries a rule on a ticket: what it would do, why it would fail, an unknown ticket', async () => {
    const { tab, dialog, text, texts, click, type, reply } = await openAutomations();
    await click(tab().querySelector('button[aria-label="Try Urgent tickets on a ticket"]'));
    const attempt = async (issue: string, body: object, status = 200) => {
      await type('input.ticket', issue);
      await click(dialog().querySelector('button.confirm'));
      return reply((url, method) => url.includes('/automations/a1/') && method === 'POST', body, status);
    };
    const sent = await attempt(' plat-12 ', { issueKey: 'PLAT-12', conditionMet: true, failure: null, actions: [{ kind: 'set_field', changed: true, issueKey: null }] });
    expect(sent.request.body).toEqual({ issue: 'PLAT-12' });
    expect(text(dialog().querySelector('.outcome'))).toBe('On PLAT-12, it would:');
    expect(texts('.result li', dialog())).toEqual(['Set a field']);
    await attempt('PLAT-14', { issueKey: 'PLAT-14', conditionMet: false, failure: null, actions: [] });
    expect(text(dialog().querySelector('.result'))).toBe('PLAT-14 does not match the condition: nothing would be done.');
    await attempt('PLAT-15', {
      issueKey: 'PLAT-15',
      conditionMet: true,
      actions: [],
      failure: { action: 0, code: 'condition_not_met', conditions: ['it is assigned'], errors: [] },
    });
    expect(text(dialog().querySelector('.result'))).toContain('Action 1. The transition has conditions that are not met:');
    expect(texts('.result li', dialog())).toEqual(['it is assigned']);
    expect(await axeViolations(dialog())).toEqual([]);
    await attempt('NOPE-1', { status: 400, code: 'validation_failed', title: 'Invalid', errors: [{ field: 'issue', code: 'unknown_issue' }] }, 400);
    expect(text(dialog().querySelector('mat-error'))).toBe('This ticket does not exist.');
    expect(text(dialog().querySelector('.result'))).toBe('');
  });

  it('shows each run with its result and errors, filters them and goes further', async () => {
    const { tab, text, texts, click, choose, reply } = await openAutomations(RULES, RUNS, 'next');
    const log = () => tab().querySelector('app-automation-log')!;
    const details = () => texts('td.detail', log());
    expect(texts('.status-text', log())).toEqual(['check_circle Done', 'error Failed', 'block Stopped']);
    expect(details()).toEqual([
      'Set a field: already soCreate a ticket: PLAT-13',
      'Action 2. The ticket would not be valid:Environment: This field is required.',
      'Rules were starting one another: likely a loop.',
    ]);
    expect(log().querySelector('td a')?.getAttribute('href')).toBe('/issues/PLAT-12');
    await click(log().querySelector('button.more'));
    const next = await reply((url) => url.includes('cursor=next'), { items: [run('n4')], nextCursor: null });
    expect(next.request.urlWithParams).toContain('/automation-runs');
    expect(details()).toHaveLength(4);
    expect(log().querySelector('button.more')).toBeNull();

    await choose('mat-select.filter-status', 'Failed', log());
    const filtered = await reply((url) => url.includes('status=failed'), { items: [], nextCursor: null });
    expect(filtered.request.urlWithParams).not.toContain('cursor');
    expect(text(log().querySelector('.empty'))).toBe('No run to show.');
  });
});
