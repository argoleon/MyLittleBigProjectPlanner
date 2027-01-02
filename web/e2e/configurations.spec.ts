import type { Locator, Page } from '@playwright/test';

import { SESSION, accessibilityViolations, expect, test } from './fixtures';

/**
 * Project configurations (L04-US01), with the API mocked: a configuration
 * admin creates one and publishes a draft after reviewing its projects;
 * axe-core on every screen, in both themes and languages.
 */

const DEFAULT = {
  id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7a01',
  name: 'Default configuration',
  nameTranslations: { fr: 'Configuration par défaut', en: 'Default configuration' },
  isDefault: true,
  projectCount: 3,
  published: { number: 1, publishedAt: '2026-11-10T09:00:00Z' },
  draft: null,
  version: 1,
};

const SOFTWARE = {
  ...DEFAULT,
  id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7a02',
  name: 'Software development',
  nameTranslations: { fr: 'Développement logiciel', en: 'Software development' },
  isDefault: false,
  projectCount: 6,
  published: { number: 2, publishedAt: '2026-11-12T09:00:00Z' },
  draft: { number: 3, changeCount: 2, createdAt: '2026-11-13T08:00:00Z' },
  version: 5,
};

const SUPPORT = {
  ...SOFTWARE,
  id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7a03',
  name: 'Support',
  nameTranslations: { fr: 'Support', en: 'Support' },
  projectCount: 0,
  published: { number: 1, publishedAt: '2026-11-13T09:00:00Z' },
  draft: null,
  version: 1,
};

const PROJECTS = [
  { id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7c03', name: 'Identity platform', key: 'PLAT', archived: false },
  { id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7c04', name: 'Legacy CRM', key: 'CRM', archived: true },
  { veiled: true, id: '5d0c2c1e-8a3b-8f4e-9c1d-2b3a4c5d6e7f' },
];

const PROJECT = {
  id: PROJECTS[0].id,
  type: 'project',
  name: 'Identity platform',
  key: 'PLAT',
  description: '',
  objectives: '',
  startDate: null,
  endDate: null,
  health: 'on_track',
  archived: false,
  confidential: false,
  owners: [],
  parents: [],
  version: 1,
};

const TYPE = (id: string, key: string, en: string, color: string, icon: string, parentIds: string[], level: number, isSubtask = false) => ({
  id,
  key,
  label: en,
  labelTranslations: { fr: en, en },
  icon,
  color,
  isSubtask,
  parentIds,
  workflowId: 'w1',
  level,
  version: 1,
});

const STATUS = (id: string, key: string, fr: string, en: string, category: string, isInitial = false) => ({
  id,
  key,
  label: en,
  labelTranslations: { fr, en },
  portalLabel: null,
  portalLabelTranslations: {},
  category,
  isInitial,
  layout: null as { x: number; y: number } | null,
  version: 1,
});

/** The standard workflow of mockup 11, followed by every type. */
const NO_RULES = { conditions: { roleIds: [], groupIds: [] }, validators: [], postFunctions: [] };

const TRANSITION = (id: string, fr: string, en: string, fromId: string | null, toId: string, rules: object = NO_RULES) => ({
  id,
  name: en,
  nameTranslations: { fr, en },
  fromId,
  toId,
  rules,
  version: 1,
});

/** What the transition rules name. */
const REFERENCES = {
  roles: [{ id: 'r1', label: 'Reviewer', labelTranslations: { fr: 'Relecteur', en: 'Reviewer' } }],
  groups: [{ id: 'g1', name: 'Quality' }],
  members: [],
};

const STANDARD = {
  id: 'w1',
  key: 'standard',
  label: 'Standard workflow',
  labelTranslations: { fr: 'Workflow standard', en: 'Standard workflow' },
  issueTypeIds: ['t1', 't2', 't3', 't4', 't5'],
  statuses: [
    STATUS('s1', 'todo', 'À faire', 'To do', 'todo', true),
    STATUS('s2', 'in_progress', 'En cours', 'In progress', 'in_progress'),
    STATUS('s3', 'in_review', 'En revue', 'In review', 'in_progress'),
    STATUS('s4', 'done', 'Terminé', 'Done', 'done'),
    STATUS('s5', 'cancelled', 'Annulé', 'Cancelled', 'done'),
  ],
  transitions: [
    TRANSITION('x1', 'Démarrer', 'Start', 's1', 's2', {
      conditions: { roleIds: [], groupIds: [] },
      validators: [],
      postFunctions: [{ kind: 'assign', assignTo: 'current_user' }],
    }),
    TRANSITION('x2', 'Passer en revue', 'Send to review', 's2', 's3', {
      conditions: { roleIds: [], groupIds: [] },
      validators: ['f3'],
      postFunctions: [],
    }),
    TRANSITION('x3', 'Refuser', 'Reject', 's3', 's2'),
    TRANSITION('x4', 'Valider', 'Validate', 's3', 's4', {
      conditions: { roleIds: ['r1'], groupIds: ['g1'] },
      validators: [],
      postFunctions: [{ kind: 'add_comment', text: 'Validated' }],
    }),
    TRANSITION('x5', 'Annuler', 'Cancel', null, 's5'),
  ],
  problems: [],
  version: 1,
};

const TYPES = [
  TYPE('t1', 'epic', 'Epic', 'epic', 'bolt', [], 1),
  TYPE('t2', 'story', 'Story', 'story', 'bookmark', ['t1'], 2),
  TYPE('t3', 'task', 'Task', 'task', 'task_alt', ['t1'], 2),
  TYPE('t4', 'bug', 'Bug', 'bug', 'bug_report', ['t1'], 2),
  TYPE('t5', 'subtask', 'Sub-task', 'task', 'subdirectory_arrow_right', ['t2', 't3', 't4'], 3, true),
];

const VALUE = (id: string, fr: string, en: string, published = true) => ({
  id,
  label: en,
  labelTranslations: { fr, en },
  active: true,
  published,
  children: [],
});

/** Mockup 12: Application, a single select with its rules, and the two system fields. */
const FIELDS = [
  {
    id: 'f1',
    key: 'application',
    label: 'Application',
    labelTranslations: { fr: 'Application', en: 'Application' },
    kind: 'single_select',
    options: { values: [VALUE('v1', 'Annuaire', 'Directory'), VALUE('v2', 'Messagerie', 'Mail'), VALUE('v3', 'ERP', 'ERP', false)] },
    isSystem: false,
    allTypes: false,
    issueTypeIds: ['t2', 't3', 't4'],
    rules: [
      { issueTypeId: 't3', statusId: null, mode: 'hidden' },
      { issueTypeId: 't4', statusId: null, mode: 'required' },
      { issueTypeId: 't2', statusId: 's4', mode: 'required' },
    ],
    version: 1,
  },
  {
    id: 'f2',
    key: 'story_points',
    label: 'Points',
    labelTranslations: { fr: 'Points', en: 'Points' },
    kind: 'number',
    options: { decimals: 1 },
    isSystem: true,
    allTypes: false,
    issueTypeIds: ['t2', 't3'],
    rules: [],
    version: 1,
  },
  {
    id: 'f3',
    key: 'remaining',
    label: 'Remaining work',
    labelTranslations: { fr: 'Reste à faire', en: 'Remaining work' },
    kind: 'number',
    options: { decimals: 2, unit: 'hours' },
    isSystem: true,
    allTypes: true,
    issueTypeIds: [],
    rules: [],
    version: 1,
  },
  {
    id: 'f4',
    key: 'gap',
    label: 'Length',
    labelTranslations: { fr: 'Durée', en: 'Length' },
    kind: 'number',
    options: { decimals: 0, formula: 'due - start' },
    isSystem: false,
    allTypes: true,
    issueTypeIds: [],
    rules: [],
    version: 1,
  },
];

/** The general screens, and a transition screen shown by Reject. */
const SCREENS = [
  {
    id: 'sc1',
    kind: 'creation',
    issueTypeId: null,
    isGeneral: true,
    name: 'Creation',
    nameTranslations: { fr: 'Création', en: 'Creation' },
    fieldIds: ['f1', 'f2', 'f3'],
    usedBy: [],
    version: 1,
  },
  {
    id: 'sc2',
    kind: 'view',
    isGeneral: true,
    name: 'View',
    nameTranslations: { fr: 'Consultation', en: 'View' },
    fieldIds: ['f1', 'f2', 'f3'],
    usedBy: [],
    version: 1,
  },
  {
    id: 'sc3',
    kind: 'transition',
    issueTypeId: null,
    isGeneral: false,
    name: 'Rejection reason',
    nameTranslations: { fr: 'Motif du refus', en: 'Rejection reason' },
    fieldIds: ['f1'],
    usedBy: [{ transitionId: 'x3', workflowId: 'w1', transition: 'Reject', workflow: 'Standard workflow' }],
    version: 1,
  },
];

const NOTIFICATION = (event: string, recipientKinds: string[], rest: object = {}) => ({
  event,
  recipientKinds,
  roleIds: [],
  groupIds: [],
  accountIds: [],
  version: 1,
  ...rest,
});

/** Jira's defaults, "Ticket created" also notifying the reviewers and the quality group. */
const NOTIFICATIONS = {
  stage: 'published',
  items: [
    NOTIFICATION('created', ['reporter', 'assignee', 'watchers'], { roleIds: ['r1'], groupIds: ['g1'] }),
    NOTIFICATION('assigned', ['assignee']),
    NOTIFICATION('status_changed', ['reporter', 'assignee', 'watchers']),
    NOTIFICATION('commented', ['reporter', 'assignee', 'watchers']),
    NOTIFICATION('mentioned', ['mentioned']),
  ],
  references: REFERENCES,
};

const AUTOMATION = (id: string, fr: string, en: string, rest: object) => ({
  id,
  name: en,
  nameTranslations: { fr, en },
  trigger: { kind: 'created' },
  condition: '',
  actions: [],
  enabled: true,
  problems: [],
  lastRun: null,
  version: 1,
  ...rest,
});

/** A rule that ran, and one broken since, switched off. */
const AUTOMATIONS = {
  stage: 'published',
  items: [
    AUTOMATION('a1', 'Tickets urgents', 'Urgent tickets', {
      condition: 'priority = highest',
      actions: [
        { kind: 'set_field', field: 'dueDate', inDays: 7 },
        { kind: 'notify', recipients: { recipientKinds: ['assignee'], groupIds: ['g1'] }, message: '{ticket} is urgent' },
      ],
      lastRun: { at: '2026-11-13T08:00:00Z', status: 'failed' },
    }),
    AUTOMATION('a2', 'Anciens tickets', 'Old tickets', {
      trigger: { kind: 'scheduled', frequency: 'weekly', weekdays: [1, 5], time: '08:00' },
      condition: 'status = todo',
      actions: [{ kind: 'transition', statusId: 'gone' }],
      enabled: false,
      problems: [{ field: 'actions[0].statusId', code: 'not_found' }],
    }),
  ],
  references: REFERENCES,
};

const RUN = (id: string, status: string, rest: object = {}) => ({
  id,
  automationId: 'a1',
  automationName: 'Urgent tickets',
  createdAt: '2026-11-13T08:00:00Z',
  issueKey: 'PLAT-12',
  status,
  trigger: 'created',
  actions: [],
  failure: null,
  ...rest,
});

const RUNS = [
  RUN('n1', 'failed', {
    failure: { action: 0, code: 'validation_failed', conditions: [], errors: [{ field: 'dueDate', code: 'required' }] },
  }),
  RUN('n2', 'done', {
    actions: [
      { kind: 'set_field', changed: true, issueKey: null },
      { kind: 'create_ticket', changed: true, issueKey: 'PLAT-13' },
    ],
  }),
  RUN('n3', 'stopped', { issueKey: null }),
];

/** The configurations' API for a configuration admin, recording what is created and published. */
async function mockConfigurations(page: Page) {
  const sent: {
    created: unknown[];
    published: (string | null)[];
    ordered: unknown[];
    fields: unknown[];
    transitions: unknown[];
    layouts: { statusId: string; x: number; y: number }[][];
    screens: unknown[];
    automations: unknown[];
    switched: unknown[];
  } = {
    created: [],
    published: [],
    ordered: [],
    fields: [],
    transitions: [],
    layouts: [],
    screens: [],
    automations: [],
    switched: [],
  };
  await page.route('**/api/v1/auth/session', (route) =>
    route.fulfill({ json: { ...SESSION, account: { ...SESSION.account, tenantRole: 'configuration_admin' } } }),
  );
  await page.route('**/api/v1/project-configs?*', (route) => route.fulfill({ json: { items: [DEFAULT, SOFTWARE], nextCursor: null } }));
  await page.route('**/api/v1/project-configs', (route) => {
    sent.created.push(route.request().postDataJSON());
    return route.fulfill({ status: 201, json: SUPPORT });
  });
  for (const config of [DEFAULT, SOFTWARE, SUPPORT]) {
    await page.route(`**/api/v1/project-configs/${config.id}`, (route) => route.fulfill({ json: config }));
    await page.route(`**/api/v1/project-configs/${config.id}/projects`, (route) =>
      route.fulfill({ json: { items: config.projectCount ? PROJECTS : [] } }),
    );
  }
  await page.route(`**/api/v1/project-configs/*/issue-types`, (route) => route.fulfill({ json: { stage: 'published', items: TYPES } }));
  await page.route(`**/api/v1/project-configs/*/workflows`, (route) =>
    route.fulfill({ json: { stage: 'published', items: [STANDARD], references: REFERENCES } }),
  );
  await page.route(`**/api/v1/project-configs/transition-roles`, (route) => route.fulfill({ json: REFERENCES.roles }));
  await page.route(`**/api/v1/project-configs/*/screens`, (route) => route.fulfill({ json: { stage: 'published', items: SCREENS } }));
  await page.route(`**/api/v1/project-configs/*/notification-rules`, (route) => route.fulfill({ json: NOTIFICATIONS }));
  await page.route(`**/api/v1/project-configs/*/automations`, (route) => {
    if (route.request().method() === 'GET') return route.fulfill({ json: AUTOMATIONS });
    const body = route.request().postDataJSON() as { nameTranslations: { en: string } };
    sent.automations.push(body);
    return route.fulfill({ status: 201, json: { ...AUTOMATION('a3', '', body.nameTranslations.en, {}), ...body } });
  });
  await page.route(`**/api/v1/project-configs/*/automations/*/switch`, (route) => {
    sent.switched.push(route.request().postDataJSON());
    return route.fulfill({ status: 204 });
  });
  await page.route(`**/api/v1/project-configs/*/automations/*/test`, (route) =>
    route.fulfill({
      json: { issueKey: 'PLAT-12', conditionMet: true, failure: null, actions: [{ kind: 'set_field', changed: true, issueKey: null }] },
    }),
  );
  await page.route(`**/api/v1/project-configs/*/automation-runs*`, (route) => route.fulfill({ json: { items: RUNS, nextCursor: null } }));
  await page.route('**/api/v1/search/suggestions', (route) => route.fulfill({ json: { from: 0, to: 0, suggestions: [] } }));
  await page.route(`**/api/v1/project-configs/*/screens/*`, (route) => {
    const body = route.request().postDataJSON() as object;
    sent.screens.push(body);
    return route.fulfill({ json: { ...SCREENS[1], ...body, version: 2 } });
  });
  await page.route(`**/api/v1/project-configs/transition-candidates*`, (route) =>
    route.fulfill({ json: [{ kind: 'group', id: 'g1', name: 'Quality', email: null }] }),
  );
  await page.route(`**/api/v1/project-configs/*/workflows/*/layout`, (route) => {
    const { statuses } = route.request().postDataJSON() as { statuses: { statusId: string; x: number; y: number }[] };
    sent.layouts.push(statuses);
    const at = (id: string) => statuses.find((s) => s.statusId === id);
    return route.fulfill({
      json: {
        ...STANDARD,
        statuses: STANDARD.statuses.map((s) => ({ ...s, layout: at(s.id) ? { x: at(s.id)!.x, y: at(s.id)!.y } : null })),
        version: sent.layouts.length + 1,
      },
    });
  });
  await page.route(`**/api/v1/project-configs/*/workflow-transitions/*`, (route) => {
    sent.transitions.push(route.request().postDataJSON());
    return route.fulfill({ json: STANDARD });
  });
  await page.route(`**/api/v1/project-configs/*/fields`, (route) => route.fulfill({ json: { stage: 'published', items: FIELDS } }));
  await page.route(`**/api/v1/project-configs/*/fields/*`, (route) => {
    const body = route.request().postDataJSON() as object;
    sent.fields.push(body);
    return route.fulfill({ json: { ...FIELDS[0], ...body, version: 2 } });
  });
  await page.route(`**/api/v1/project-configs/*/formula-preview`, (route) => {
    const { options, issue } = route.request().postDataJSON() as { options: { formula: string }; issue?: string };
    const position = options.formula.indexOf('nope');
    return route.fulfill({
      json: position < 0 ? { value: issue ? 12 : null, issueKey: issue } : { value: null, problem: { code: 'unknown_field', position, length: 4 } },
    });
  });
  await page.route(`**/api/v1/project-configs/*/issue-types/order`, (route) => {
    const ids = (route.request().postDataJSON() as { ids: string[] }).ids;
    sent.ordered.push(ids);
    return route.fulfill({ json: { stage: 'draft', items: ids.map((id) => TYPES.find((t) => t.id === id)) } });
  });
  await page.route(`**/api/v1/project-configs/${SOFTWARE.id}/publish-impact`, (route) =>
    route.fulfill({ json: { projects: PROJECTS, removedTypes: [], removedStatuses: [], workflowProblems: [], automationProblems: [], needsMigration: false, version: 5 } }),
  );
  await page.route(`**/api/v1/project-configs/${SOFTWARE.id}/publish`, (route) => {
    sent.published.push(route.request().headers()['if-match'] ?? null);
    return route.fulfill({
      json: { ...SOFTWARE, published: { number: 3, publishedAt: '2026-11-13T10:00:00Z' }, draft: null, version: 6 },
    });
  });
  await page.route(`**/api/v1/nodes/${PROJECT.id}`, (route) => route.fulfill({ json: PROJECT }));
  await page.route(`**/api/v1/nodes/${PROJECT.id}/configuration`, (route) =>
    route.fulfill({ json: { id: SOFTWARE.id, name: SOFTWARE.name, projectCount: 6, isDefault: false } }),
  );
  return sent;
}

async function animationsDone(page: Page) {
  await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== 'running'));
}

test('a configuration admin creates a configuration, then publishes a draft after reviewing its projects', async ({ page }) => {
  const sent = await mockConfigurations(page);
  await page.goto('/admin');
  await expect(page).toHaveURL(/\/admin\/configurations$/);
  await expect(page.getByRole('tab')).toHaveText(['Project configurations']);
  await expect(page.getByRole('row')).toHaveCount(3);
  await expect(page.getByRole('row').nth(2)).toContainText('Shared by 6 projects');
  await expect(page.getByRole('row').nth(2)).toContainText('Unpublished draft · 2 changes');

  await page.getByRole('button', { name: 'New configuration' }).click();
  const dialog = page.getByRole('dialog', { name: 'New project configuration' });
  // Opened: its first field has the focus, which would otherwise move while typing.
  await expect(dialog.getByLabel('Name (Français)')).toBeFocused();
  await dialog.getByLabel('Name (Français)').fill('Support');
  await dialog.getByLabel('Name (English)').fill('Support');
  await dialog.getByRole('button', { name: 'Create' }).click();
  await expect(page).toHaveURL(new RegExp(`/admin/configurations/${SUPPORT.id}/types$`));
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Support');
  await expect(page.getByRole('button', { name: 'Publish the changes' })).toBeDisabled();
  expect(sent.created).toEqual([{ nameTranslations: { fr: 'Support', en: 'Support' } }]);

  // The shared configuration: its projects first, then its draft published.
  await page.goto(`/admin/configurations/${SOFTWARE.id}/projects`);
  await expect(page.getByRole('tab', { name: 'Projects (6)' })).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByRole('link', { name: 'Identity platform' })).toBeVisible();
  await page.getByRole('button', { name: 'Publish the changes' }).click();
  const publish = page.getByRole('dialog', { name: 'Publish “Software development”?' });
  await expect(publish.getByRole('listitem')).toHaveCount(3);
  await publish.getByRole('button', { name: 'Publish' }).click();
  await expect(page.getByRole('status')).toHaveText('Version 3 is published to its 6 projects.');
  expect(sent.published).toEqual(['"5"']);
});

test('the issue types are reordered with the keyboard alone', async ({ page }) => {
  const sent = await mockConfigurations(page);
  await page.goto(`/admin/configurations/${SOFTWARE.id}/types`);
  await expect(page.getByRole('row')).toHaveCount(6);
  const down = page.getByRole('button', { name: 'Move Bug down' });
  await down.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('status')).toHaveText('Bug moved to position 5.');
  await expect(page.locator('code.key')).toHaveText(['epic', 'story', 'task', 'subtask', 'bug']);
  expect(sent.ordered).toEqual([['t1', 't2', 't3', 't5', 't4']]);
  // Up again, from the keyboard focus.
  await page.getByRole('button', { name: 'Move Bug up' }).focus();
  await page.keyboard.press('Enter');
  await expect(page.locator('code.key')).toHaveText(['epic', 'story', 'task', 'bug', 'subtask']);
});

test('the rules of a field are set with the keyboard alone', async ({ page }) => {
  const sent = await mockConfigurations(page);
  await page.goto(`/admin/configurations/${SOFTWARE.id}/fields`);
  await page.getByRole('button', { name: 'Edit Application' }).click();
  const panel = page.getByRole('region', { name: 'Edit “Application”' });
  // Task at creation: Hidden, then Visible, then Required.
  const task = panel.getByRole('button', { name: 'Task, Creation: Hidden' });
  await task.focus();
  await page.keyboard.press('Enter');
  await expect(panel.getByRole('button', { name: 'Task, Creation: Visible' })).toBeFocused();
  await page.keyboard.press('Space');
  await expect(panel.getByRole('button', { name: 'Task, Creation: Required' })).toBeFocused();
  await panel.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByRole('status')).toHaveText('Field “Application” saved in the draft.');
  expect(sent.fields).toEqual([
    expect.objectContaining({
      rules: [
        { issueTypeId: 't4', statusId: null, mode: 'required' },
        { issueTypeId: 't2', statusId: 's4', mode: 'required' },
        { issueTypeId: 't3', statusId: null, mode: 'required' },
      ],
    }),
  ]);
});

test('a formula is completed with the keyboard, corrected where it is wrong, then tried on a ticket', async ({ page }) => {
  const sent = await mockConfigurations(page);
  await page.goto(`/admin/configurations/${SOFTWARE.id}/fields`);
  await page.getByRole('button', { name: 'Edit Length' }).press('Enter');
  const panel = page.getByRole('region', { name: 'Edit “Length”' });
  const formula = panel.getByRole('combobox', { name: 'Formula' });
  await formula.fill('rou');
  await expect(page.getByRole('option', { name: /^round/ })).toBeVisible();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await expect(formula).toHaveValue('round()');
  // The cursor is between the parentheses.
  await page.keyboard.type('nope');
  await expect(page.getByRole('option')).toHaveCount(0);
  await page.keyboard.press('Enter');
  await expect(panel.getByRole('alert').filter({ hasText: 'This field does not exist. (character 7)' })).toBeVisible();
  // What is wrong is selected: typing replaces it.
  await page.keyboard.type('due - start');
  await expect(formula).toHaveValue('round(due - start)');
  await panel.getByLabel('Try on the ticket').fill('plat-12');
  await page.keyboard.press('Enter');
  await expect(panel.getByRole('status')).toHaveText('On PLAT-12: 12');
  await panel.getByRole('button', { name: 'Save' }).press('Enter');
  await expect(page.getByText('saved in the draft.')).toBeVisible();
  expect(sent.fields).toEqual([expect.objectContaining({ options: { decimals: 0, formula: 'round(due - start)' } })]);
});

test('the diagram of a workflow is edited with the pointer, then with the keyboard alone', async ({ page }) => {
  const sent = await mockConfigurations(page);
  await page.goto(`/admin/configurations/${SOFTWARE.id}/workflows`);
  const diagram = page.getByRole('group', { name: 'Diagram of Standard workflow' });
  const review = diagram.getByRole('button', { name: /^Status In review/ });
  const place = (x: number, y: number) => expect.objectContaining({ statusId: 's3', x, y });

  // Dragged 60 px down: saved once dropped, on the grid, and no menu opens.
  await review.scrollIntoViewIfNeeded();
  await animationsDone(page);
  const box = (await review.boundingBox())!;
  const center = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
  await page.mouse.move(center.x, center.y);
  await page.mouse.down();
  await page.mouse.move(center.x + 30, center.y + 40, { steps: 4 });
  await page.mouse.move(center.x, center.y + 60, { steps: 4 });
  await page.mouse.up();
  await expect.poll(() => sent.layouts.length).toBe(1);
  expect(sent.layouts[0]).toContainEqual(place(560, 110));
  await expect(page.getByRole('menu')).toHaveCount(0);

  // From the handle of To do onto Done, out of sight: the diagram scrolls. The dialog knows both ends.
  const todo = diagram.getByRole('button', { name: /^Status To do/ });
  const done = diagram.getByRole('button', { name: /^Status Done/ });
  await todo.hover();
  const from = (await todo.boundingBox())!;
  const visible = (await page.locator('app-workflow-graph .scroller').boundingBox())!;
  await page.mouse.move(from.x + from.width, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(visible.x + visible.width - 20, from.y + from.height / 2, { steps: 8 });
  await expect(done).toBeInViewport({ ratio: 1 });
  const to = (await done.boundingBox())!;
  await page.mouse.move(to.x + to.width / 2, to.y + to.height / 2, { steps: 4 });
  await page.mouse.up();
  const dialog = page.getByRole('dialog', { name: 'New transition' });
  await expect(dialog.getByRole('combobox', { name: 'From' })).toHaveText('To do');
  await expect(dialog.getByRole('combobox', { name: 'To', exact: true })).toHaveText('Done');
  expect(await page.evaluate(() => getSelection()?.toString())).toBe('');
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);

  // The same with the keyboard alone.
  await review.focus();
  await page.keyboard.press('ArrowLeft');
  await page.keyboard.press('ArrowLeft');
  await expect.poll(() => sent.layouts.length).toBe(2);
  expect(sent.layouts[1]).toContainEqual(place(540, 110));
  await page.keyboard.press('Control+z');
  await expect.poll(() => sent.layouts.length).toBe(3);
  expect(sent.layouts[2]).toContainEqual(place(560, 110));
  await expect(page.getByRole('status')).toHaveText('Last change undone.');
  await review.focus();
  await page.keyboard.press('Enter');
  await page.getByRole('menuitem', { name: 'Add a transition from here' }).press('Enter');
  await expect(dialog.getByRole('combobox', { name: 'From' })).toHaveText('In review');
});

test('a transition is restricted to a role, requires a field and gets post-functions in order', async ({ page }) => {
  const sent = await mockConfigurations(page);
  await page.goto(`/admin/configurations/${SOFTWARE.id}/workflows`);
  // The rules of each transition, summed up.
  const validate = page.getByRole('row', { name: /Validate/ });
  await expect(validate).toContainText('Only: Reviewer, Quality');
  await expect(validate).toContainText('Adds a comment');
  await expect(page.getByRole('row', { name: /Send to review/ })).toContainText('Requires Remaining work');

  await page.getByRole('button', { name: 'Edit Reject' }).click();
  const dialog = page.getByRole('dialog', { name: 'Change the transition' });
  // The dialog focuses its first field once opened: only then is focus ours
  // to move (otherwise Enter may land on another control, such as Cancel).
  await expect(dialog.locator(':focus')).toHaveCount(1);
  await dialog.getByRole('combobox', { name: 'Roles' }).focus();
  await page.keyboard.press('Enter');
  await page.getByRole('option', { name: 'Reviewer' }).click();
  // A multiple select stays open: closed from its backdrop, the dialog stays.
  await page.locator('.cdk-overlay-backdrop').last().click();
  await dialog.getByRole('combobox', { name: 'Fields that must be filled in' }).focus();
  await page.keyboard.press('Enter');
  await page.getByRole('option', { name: 'Remaining work' }).click();
  await page.locator('.cdk-overlay-backdrop').last().click();
  await dialog.getByRole('button', { name: 'Add a post-function' }).press('Enter');
  await dialog.getByRole('combobox', { name: 'Post-function 1' }).focus();
  await page.keyboard.press('Enter');
  await page.getByRole('option', { name: 'Add a comment' }).click();
  await dialog.getByLabel('Comment').fill('Sent back');
  await dialog.getByRole('button', { name: 'Add a post-function' }).press('Enter');
  // Assign first: moved up.
  await dialog.getByRole('button', { name: 'Move post-function 2 up' }).press('Enter');
  await dialog.getByRole('button', { name: 'Save' }).press('Enter');
  await expect(page.getByRole('status')).toHaveText('Transition saved in “Standard workflow”.');
  expect(sent.transitions).toEqual([
    expect.objectContaining({
      rules: {
        screenId: null,
        conditions: { roleIds: ['r1'], groupIds: [] },
        validators: ['f3'],
        postFunctions: [
          { kind: 'assign', assignTo: 'current_user' },
          { kind: 'add_comment', text: 'Sent back' },
        ],
      },
    }),
  ]);
});

test('conditions are combined in groups with the keyboard, and read back in words', async ({ page }) => {
  const sent = await mockConfigurations(page);
  await page.goto(`/admin/configurations/${SOFTWARE.id}/workflows`);
  await page.getByRole('button', { name: 'Edit Reject' }).click();
  const dialog = page.getByRole('dialog', { name: 'Change the transition' });
  await expect(dialog.locator(':focus')).toHaveCount(1);
  const choose = async (select: Locator, option: string) => {
    await select.focus();
    await page.keyboard.press('Enter');
    await page.getByRole('option', { name: option, exact: true }).click();
    await expect(page.getByRole('option')).toHaveCount(0);
  };
  await dialog.getByRole('button', { name: 'Combine more conditions' }).press('Enter');
  // The focus goes to the first condition.
  await expect(dialog.getByRole('combobox', { name: 'Condition 1' })).toBeFocused();
  await choose(dialog.getByRole('combobox', { name: 'Field', exact: true }), 'Remaining work');
  await dialog.getByLabel('Value').fill('3');
  await dialog.getByRole('button', { name: 'Add a group' }).press('Enter');
  await choose(dialog.getByRole('combobox', { name: 'Condition 2.1' }), 'Status of the sub-tasks');
  await dialog.getByRole('button', { name: 'Add a condition' }).first().press('Enter');
  await choose(dialog.getByRole('combobox', { name: 'Condition 2.2' }), 'Assignee');
  await expect(dialog.locator('.summary li')).toHaveText(['Remaining work is 3', 'every sub-task is Done, or it is assigned to whoever takes it']);
  expect(await accessibilityViolations(page)).toEqual([]);
  await dialog.getByRole('button', { name: 'Save' }).press('Enter');
  await expect(page.getByRole('status')).toHaveText('Transition saved in “Standard workflow”.');
  expect(sent.transitions).toEqual([
    expect.objectContaining({
      rules: expect.objectContaining({
        conditions: {
          roleIds: [],
          groupIds: [],
          group: {
            mode: 'all',
            conditions: [
              { kind: 'field', fieldId: 'f3', operator: 'equals', value: 3 },
              {
                kind: 'group',
                group: {
                  mode: 'any',
                  conditions: [
                    { kind: 'subtasks', quantifier: 'all', statusCategories: ['done'] },
                    { kind: 'assignee', person: 'current_user' },
                  ],
                },
              },
            ],
          },
        },
      }),
    }),
  ]);
});

test('an automation is written with the keyboard, tried on a ticket and switched off', async ({ page }) => {
  const sent = await mockConfigurations(page);
  await page.goto(`/admin/configurations/${SOFTWARE.id}/automations`);
  await expect(page.getByRole('row', { name: /Urgent tickets A ticket is created/ })).toContainText('Sets Due date: day of the run + 7 d');
  await page.getByRole('button', { name: 'New automation' }).press('Enter');
  const dialog = page.getByRole('dialog', { name: 'New automation' });
  await expect(dialog.getByLabel('Name (Français)')).toBeFocused();
  const choose = async (select: Locator, option: string) => {
    await select.focus();
    await page.keyboard.press('Enter');
    await page.getByRole('option', { name: option, exact: true }).click();
    await expect(page.getByRole('option')).toHaveCount(0);
  };
  await page.keyboard.type('Relance');
  await dialog.getByLabel('Name (English)').fill('Reminder');
  await choose(dialog.getByRole('combobox', { name: 'What starts it' }), 'On a schedule');
  await dialog.getByLabel('Time', { exact: true }).fill('07:30');
  // A schedule needs a condition.
  await dialog.getByRole('button', { name: 'Save' }).press('Enter');
  await expect(dialog.locator('#automation-condition-error')).toHaveText('This field is required.');
  await dialog.getByRole('combobox', { name: 'Condition on the ticket' }).fill('status = in_review');
  await choose(dialog.getByRole('combobox', { name: 'Action 1' }), 'Comment');
  await dialog.getByRole('textbox', { name: 'Comment' }).fill('{ticket} waits for a review.');
  await dialog.getByRole('button', { name: 'Add an action' }).press('Enter');
  // The focus goes to the new action.
  await expect(dialog.getByRole('combobox', { name: 'Action 2' })).toBeFocused();
  await choose(dialog.getByRole('combobox', { name: 'Field', exact: true }), 'Priority');
  await choose(dialog.getByRole('combobox', { name: 'Value' }), 'High');
  await dialog.getByRole('button', { name: 'Move action 2 up' }).press('Enter');
  await dialog.getByRole('button', { name: 'Save' }).press('Enter');
  await expect(page.getByText('“Reminder” saved in the draft.')).toBeVisible();
  expect(sent.automations).toEqual([
    {
      nameTranslations: { fr: 'Relance', en: 'Reminder' },
      trigger: { kind: 'scheduled', frequency: 'daily', time: '07:30' },
      condition: 'status = in_review',
      actions: [
        { kind: 'set_field', field: 'priority', value: 'high' },
        { kind: 'comment', text: '{ticket} waits for a review.', public: false },
      ],
    },
  ]);

  await page.getByRole('button', { name: 'Try Urgent tickets on a ticket' }).press('Enter');
  const attempt = page.getByRole('dialog', { name: 'Try “Urgent tickets” on a ticket' });
  await expect(attempt.getByLabel('Key of the ticket')).toBeFocused();
  await page.keyboard.type('plat-12');
  await page.keyboard.press('Enter');
  await expect(attempt.getByRole('status')).toContainText('On PLAT-12, it would:');
  await attempt.getByRole('button', { name: 'Close' }).press('Enter');
  await expect(page.getByRole('dialog')).toHaveCount(0);

  await page.getByRole('switch', { name: 'Urgent tickets is on' }).press('Space');
  await expect(page.getByText('“Urgent tickets” is off: it no longer runs.')).toBeVisible();
  expect(sent.switched).toEqual([{ enabled: false }]);
});

test('the fields of a screen are added, reordered and removed with the keyboard alone', async ({ page }) => {
  const sent = await mockConfigurations(page);
  await page.goto(`/admin/configurations/${SOFTWARE.id}/screens`);
  await expect(page.getByRole('button', { name: /Rejection reason/ })).toContainText('Shown by Reject');
  await page.getByRole('button', { name: /^View/ }).focus();
  await page.keyboard.press('Enter');
  const panel = page.getByRole('region', { name: 'Edit “View”' });
  await panel.getByRole('button', { name: 'Take Application off the screen' }).focus();
  await page.keyboard.press('Enter');
  await panel.getByRole('button', { name: 'Move Remaining work up' }).focus();
  await page.keyboard.press('Enter');
  await expect(panel.locator('.on-screen .label')).toHaveText(['Remaining work', 'Points']);
  await panel.getByRole('button', { name: 'Put Application on the screen' }).focus();
  await page.keyboard.press('Enter');
  await expect(panel.locator('.on-screen .label')).toHaveText(['Remaining work', 'Points', 'Application']);
  await panel.getByRole('button', { name: 'Save' }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('status')).toHaveText('Screen “View” saved in the draft.');
  expect(sent.screens).toEqual([{ nameTranslations: { fr: 'Consultation', en: 'View' }, fieldIds: ['f3', 'f2', 'f1'] }]);
});

test('tickets using a removed status are mapped, migrated in the background, then the draft is published', async ({ page }) => {
  await mockConfigurations(page);
  // Mockup 13: "In test" goes, 38 tickets use it; "In acceptance" comes.
  await page.route(`**/api/v1/project-configs/${SOFTWARE.id}/publish-impact`, (route) =>
    route.fulfill({
      json: { projects: PROJECTS, removedTypes: [], removedStatuses: [], workflowProblems: [], automationProblems: [], needsMigration: true, version: 5 },
    }),
  );
  await page.route(`**/api/v1/project-configs/${SOFTWARE.id}/migration-plan`, (route) =>
    route.fulfill({
      json: {
        statuses: [
          {
            id: 's9',
            key: 'in_test',
            label: 'In test',
            workflow: 'Standard workflow',
            ticketCount: 38,
            targets: [
              { id: 's2', label: 'In progress', isNew: false },
              { id: 's10', label: 'In acceptance', isNew: true },
            ],
            suggestedId: null,
          },
        ],
        types: [],
        ticketTotal: 38,
        version: 5,
      },
    }),
  );
  const started: unknown[] = [];
  await page.route(`**/api/v1/project-configs/${SOFTWARE.id}/migrations`, (route) => {
    started.push({ ifMatch: route.request().headers()['if-match'], body: route.request().postDataJSON() });
    return route.fulfill({
      status: 202,
      json: { id: 'm1', state: 'pending', ticketTotal: 38, ticketsMigrated: 0, percent: 0, error: null, createdAt: '2026-11-14T10:00:00Z', finishedAt: null },
    });
  });
  await page.route(`**/api/v1/project-configs/${SOFTWARE.id}/migrations/m1`, (route) =>
    route.fulfill({
      json: { id: 'm1', state: 'done', ticketTotal: 38, ticketsMigrated: 38, percent: 100, error: null, createdAt: '2026-11-14T10:00:00Z', finishedAt: '2026-11-14T10:00:05Z' },
    }),
  );
  await page.goto(`/admin/configurations/${SOFTWARE.id}/types`);
  await page.getByRole('button', { name: 'Publish the changes' }).click();
  await page.getByRole('dialog', { name: 'Publish “Software development”?' }).getByRole('button', { name: 'Map and migrate' }).click();
  const wizard = page.getByRole('dialog', { name: 'Migrate the tickets' });
  const confirm = wizard.getByRole('button', { name: 'Migrate 38 tickets' });
  // Unmapped: the button stays disabled.
  await expect(confirm).toBeDisabled();
  await animationsDone(page);
  expect(await accessibilityViolations(page), 'migration wizard').toEqual([]);
  await wizard.getByRole('combobox', { name: 'New value for In test' }).click();
  await page.getByRole('option', { name: 'In acceptance (new)' }).click();
  await confirm.click();
  // Published once migrated: both dialogs close.
  await expect(page.getByRole('dialog')).toHaveCount(0);
  expect(started).toEqual([{ ifMatch: '"5"', body: { statusMappings: [{ fromId: 's9', toId: 's10' }], typeMappings: [] } }]);
});

for (const theme of ['light', 'dark'] as const) {
  for (const language of ['fr', 'en'] as const) {
    test.describe(`accessibility of the project configurations, ${theme} mode, ${language}`, () => {
      test.use({ theme, language });

      test('the list, the creation dialog, a configuration, its publication and a project tab have no axe-core violation', async ({
        page,
      }) => {
        // Five screens, each checked by axe-core: about 22 s alone, more when
        // its four variants run side by side.
        test.setTimeout(60_000);
        await mockConfigurations(page);
        await page.goto('/admin/configurations');
        await expect(page.getByRole('row')).toHaveCount(3);
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'list').toEqual([]);

        await page.locator('button.create').click();
        await expect(page.getByRole('dialog')).toBeVisible();
        await page.getByRole('dialog').locator('button.confirm').click();
        await expect(page.getByRole('dialog').locator('mat-error')).toHaveCount(1);
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'creation dialog').toEqual([]);
        await page.keyboard.press('Escape');

        await page.goto(`/admin/configurations/${SOFTWARE.id}/projects`);
        await expect(page.getByRole('row')).toHaveCount(4);
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'configuration').toEqual([]);

        await page.locator('button.publish').click();
        await expect(page.getByRole('dialog').getByRole('listitem')).toHaveCount(3);
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'publication').toEqual([]);
        await page.keyboard.press('Escape');

        await page.goto(`/admin/configurations/${SOFTWARE.id}/types`);
        await expect(page.locator('app-types-tab tr[mat-row]')).toHaveCount(5);
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'types').toEqual([]);
        await page.locator('app-types-tab button.edit').nth(4).click();
        await expect(page.locator('app-type-editor')).toBeVisible();
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'type panel').toEqual([]);

        await page.goto(`/admin/configurations/${SOFTWARE.id}/workflows`);
        await expect(page.locator('app-workflow-graph [data-category]')).toHaveCount(5);
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'workflows').toEqual([]);
        await page.locator('button.add-status').click();
        await expect(page.getByRole('dialog')).toBeVisible();
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'status dialog').toEqual([]);
        await page.keyboard.press('Escape');
        await expect(page.getByRole('dialog')).toHaveCount(0);
        await page.locator('button.edit-transition').nth(3).click();
        await expect(page.getByRole('dialog').locator('app-transition-rules mat-chip')).toHaveCount(1);
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'transition dialog with its rules').toEqual([]);
        await page.keyboard.press('Escape');

        await page.goto(`/admin/configurations/${SOFTWARE.id}/fields`);
        await expect(page.locator('app-fields-tab tr[mat-row]')).toHaveCount(4);
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'fields').toEqual([]);
        await page.locator('app-fields-tab button.edit').first().click();
        await expect(page.locator('app-rules-grid button.mode')).toHaveCount(3 * 6);
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'field panel').toEqual([]);
        await page.locator('app-fields-tab button.edit').last().click();
        await page.locator('app-formula-editor input.ticket').fill('PLAT-12');
        await page.locator('app-formula-editor button.try').click();
        await expect(page.locator('app-formula-editor .value')).toHaveText('12');
        await page.locator('app-formula-editor textarea').fill('nope');
        await page.keyboard.press('Escape');
        await page.locator('app-formula-editor button.try').click();
        await expect(page.locator('#formula-error p')).toBeVisible();
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'formula').toEqual([]);

        await page.goto(`/admin/configurations/${SOFTWARE.id}/screens`);
        await expect(page.locator('app-screens-tab button.item')).toHaveCount(3);
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'screens').toEqual([]);
        await page.locator('app-screens-tab button.item').nth(2).click();
        await expect(page.locator('app-screen-editor .lines .line')).toHaveCount(1);
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'screen editor').toEqual([]);

        await page.goto(`/admin/configurations/${SOFTWARE.id}/notifications`);
        await expect(page.locator('app-notifications-tab tr[mat-row]')).toHaveCount(5);
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'notifications').toEqual([]);
        await page.locator('app-notifications-tab button.edit').first().click();
        await expect(page.getByRole('dialog').locator('mat-chip')).toHaveCount(1);
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'notification dialog').toEqual([]);
        await page.keyboard.press('Escape');

        await page.goto(`/nodes/${PROJECT.id}/configuration`);
        await expect(page.locator('app-node-configuration-tab .uses')).toBeVisible();
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'project configuration tab').toEqual([]);
      });

      test('the automations, their editor, a try and their log have no axe-core violation', async ({ page }) => {
        await mockConfigurations(page);
        await page.goto(`/admin/configurations/${SOFTWARE.id}/automations`);
        await expect(page.locator('app-automation-log tr[mat-row]')).toHaveCount(3);
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'automations').toEqual([]);

        // The broken rule: its problem is said on opening it.
        await page.locator('app-automations-tab button.edit').nth(1).click();
        await expect(page.getByRole('dialog').locator('.error-hint')).toHaveCount(1);
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'editor of a schedule').toEqual([]);
        await page.keyboard.press('Escape');
        await expect(page.getByRole('dialog')).toHaveCount(0);

        await page.locator('app-automations-tab button.edit').first().click();
        await expect(page.getByRole('dialog').locator('mat-chip')).toHaveCount(1);
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'editor of a notification').toEqual([]);
        await page.keyboard.press('Escape');
        await expect(page.getByRole('dialog')).toHaveCount(0);

        await page.locator('app-automations-tab button.test').first().click();
        await page.getByRole('dialog').locator('input.ticket').fill('PLAT-12');
        await page.getByRole('dialog').locator('button.confirm').click();
        await expect(page.getByRole('dialog').locator('.outcome')).toBeVisible();
        await animationsDone(page);
        expect(await accessibilityViolations(page), 'try').toEqual([]);
      });
    });
  }
}
