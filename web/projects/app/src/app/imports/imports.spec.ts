/**
 * Tests of the import assistant (P01-US01), the API mocked at the HTTP
 * level and the real translations: the list, each step (connection tested
 * or refused, projects, mapping, dry run, progress, stop and resume,
 * report), running an import again with its conflicts (P01-US04), and the
 * rules of the mapping form; accessibility of each step.
 */
import { Type } from '@angular/core';
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { Router, provideRouter } from '@angular/router';
import { Import, ImportConnection, ImportDetail, ImportProposal, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { ImportNewPage } from './import-new-page';
import { ImportPage } from './import-page';
import { IMPORT_POLL_MS, canGiveUp, isRunning, lossKey, reasonKey } from './imports';
import { ImportsTab } from './imports-tab';
import { adaptStatuses, controlsByPath, fieldMapping, fieldValue, mappingForm, mappingInput, projectKey, startingMapping } from './mapping-form';

const IMPORTS = '/api/v1/imports';
const CONNECTIONS = '/api/v1/import-connections';

const CONNECTION: ImportConnection = {
  id: 'c1',
  system: 'jira',
  name: 'Support Jira',
  site: 'https://acme.example',
  login: 'ana@acme.example',
  createdAt: '2027-01-05T09:00:00Z',
  version: 4,
};

const ITEM: Import = {
  id: 'i1',
  system: 'jira',
  site: 'https://acme.example',
  connectionId: 'c1',
  requestedBy: 'Ana Silva',
  state: 'mapping',
  failure: null,
  canMap: true,
  doneCount: 0,
  totalCount: 1200,
  projects: [{ id: '10', key: 'SUP', name: 'Support', target: null, projectId: null, since: null }],
  createdAt: '2027-01-05T09:30:00Z',
  completedAt: null,
  previousId: null,
  conflictRule: 'report',
  counts: null,
  version: 7,
};

const DETAIL: ImportDetail = {
  import: ITEM,
  configId: null,
  catalog: {
    types: [
      {
        id: 't1',
        name: 'Task',
        isSubtask: false,
        statuses: [
          { id: 's1', name: 'To Do', category: 'todo' },
          { id: 's2', name: 'Waiting', category: 'in_progress' },
        ],
      },
    ],
    fields: [
      { id: 'f1', name: 'Customer', kind: 'text', canCreate: true, choices: [] },
      { id: 'f2', name: 'Sprint', kind: null, canCreate: false, choices: [] },
      { id: 'f3', name: 'Begins', kind: 'date', canCreate: true, choices: [] },
    ],
    priorities: ['Major'],
    people: [
      { id: 'p1', name: 'Bob Martin', email: 'bob@acme.example' },
      { id: 'p2', name: 'Former Colleague', email: null },
    ],
  },
  mapping: null,
  report: null,
};

const TODO = { id: 'd1', labelTranslations: { en: 'To do', fr: 'À faire' } };
const DOING = { id: 'd2', labelTranslations: { en: 'In progress', fr: 'En cours' } };
const WAITING = { id: 'd3', labelTranslations: { en: 'Waiting', fr: 'En attente' } };
const PROPOSAL: ImportProposal = {
  mapping: {
    types: { t1: { typeId: 'x1', statuses: { s1: 'd1', s2: 'd2' } } },
    fields: { f1: { action: 'create', fieldId: null }, f2: { action: 'ignore', fieldId: null }, f3: { action: 'start_date', fieldId: null } },
    priorities: { Major: 'high' },
    people: { p1: 'm1' },
  },
  startDateFields: ['f3'],
  types: [
    { id: 'x1', isSubtask: false, labelTranslations: { en: 'Task', fr: 'Tâche' }, statuses: [TODO, DOING] },
    { id: 'x2', isSubtask: false, labelTranslations: { en: 'Bug', fr: 'Anomalie' }, statuses: [TODO, WAITING] },
  ],
  fields: [{ id: 'y1', labelTranslations: { en: 'Client', fr: 'Client' }, accepts: ['f1'] }],
};

const CONFIGS = {
  items: [
    { id: 'k1', isDefault: false, nameTranslations: { en: 'Support' } },
    { id: 'k2', isDefault: true, nameTranslations: { en: 'Standard' } },
  ],
  nextCursor: null,
};
const MEMBERS = {
  items: [
    { accountId: 'm1', displayName: 'Bob Martin', email: 'bob@acme.example', status: 'active' },
    { accountId: 'm2', displayName: 'Camille Petit', email: 'camille@acme.example', status: 'active' },
    { accountId: 'm3', displayName: 'Camille Ancien', email: 'old@acme.example', status: 'suspended' },
  ],
  nextCursor: null,
};
const PROJECTS = {
  items: [
    { id: 'n1', key: 'OPS', name: 'Operations', archived: false },
    { id: 'n2', key: 'OLD', name: 'Archive', archived: true },
  ],
};

const at = (change: Partial<Import>, more: Partial<ImportDetail> = {}): ImportDetail => ({
  ...DETAIL,
  ...more,
  import: { ...ITEM, ...change },
});

const refused = (status: number, code: string, errors: object[] = []) => ({ type: `urn:mlbpp:problem:${code}`, title: code, status, code, errors });

function setup() {
  TestBed.configureTestingModule({
    providers: [
      provideRouter([{ path: '**', children: [] }]),
      provideApi(),
      provideHttpClientTesting(),
      provideI18nTesting(),
      provideMaterialDefaults(),
    ],
  });
  const http = TestBed.inject(HttpTestingController);
  let poll: () => void = () => undefined;
  const real = globalThis.setInterval;
  vi.spyOn(globalThis, 'setInterval').mockImplementation(((run: () => void, ms?: number) => {
    if (ms !== IMPORT_POLL_MS) return real(run, ms);
    poll = run;
    return 0;
  }) as typeof setInterval);
  const settle = async (ms = 10) => {
    for (let i = 0; i < 4; i++) {
      await new Promise((resolve) => setTimeout(resolve, ms));
      TestBed.tick();
    }
  };
  const next = async (method: string, url: string): Promise<TestRequest> => {
    for (let i = 0; i < 50; i++) {
      const [request] = http.match((r) => r.method === method && r.url === url);
      if (request) return request;
      await settle(5);
    }
    throw new Error(`no ${method} ${url}`);
  };
  const answer = async (method: string, url: string, body: object | null, status = 200) => {
    const request = await next(method, url);
    request.flush(body, { status, statusText: status < 400 ? 'OK' : 'Error' });
    await settle();
    return request.request;
  };
  const show = async <T>(component: Type<T>, inputs: Record<string, unknown> = {}) => {
    const fixture = TestBed.createComponent(component);
    for (const [name, value] of Object.entries(inputs)) fixture.componentRef.setInput(name, value);
    document.body.appendChild(fixture.nativeElement);
    await settle();
    return fixture.nativeElement as HTMLElement;
  };
  const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim() ?? '';
  const click = async (element: Element | null | undefined) => {
    (element as HTMLElement).click();
    await settle();
  };
  const button = (host: Element, label: string) => Array.from(host.querySelectorAll('button')).find((b) => text(b).includes(label));
  const type = async (input: Element | null | undefined, value: string) => {
    const field = input as HTMLInputElement;
    field.dispatchEvent(new Event('focusin'));
    field.dispatchEvent(new Event('focus'));
    field.value = value;
    field.dispatchEvent(new Event('input'));
    await settle();
  };
  /** Opens the select labelled `label` and picks `option`. */
  const field = (host: Element, label: string) =>
    Array.from(host.querySelectorAll('mat-form-field')).find((f) => text(f.querySelector('mat-label')) === label)!;
  const options = () => Array.from(document.querySelectorAll('mat-option'));
  const pick = async (host: Element, label: string, option: string) => {
    await click(field(host, label).querySelector('.mat-mdc-select-trigger'));
    await click(options().find((o) => text(o) === option));
  };
  const dialog = () => document.querySelector<HTMLElement>('mat-dialog-container')!;
  /** The page of an import, and what its mapping step loads. */
  const open = async (detail: ImportDetail) => {
    const page = await show(ImportPage, { id: 'i1' });
    await answer('GET', `${IMPORTS}/i1`, detail);
    return page;
  };
  const openMapping = async (detail = DETAIL, config = 'k2') => {
    const page = await open(detail);
    await answerMapping(config);
    return page;
  };
  const answerMapping = async (config = 'k2') => {
    await answer('GET', '/api/v1/project-configs', CONFIGS);
    await answer('GET', '/api/v1/tenant/members', MEMBERS);
    const proposal = await answer('POST', `${IMPORTS}/i1/proposal`, PROPOSAL);
    expect(proposal.body).toEqual({ configId: config });
    await answer('GET', `/api/v1/project-configs/${config}/projects`, PROJECTS);
  };
  return { http, settle, next, answer, show, text, click, button, type, field, options, pick, dialog, open, openMapping, answerMapping, poll: () => poll() };
}

afterEach(() => {
  vi.restoreAllMocks();
  document.body.innerHTML = '';
  try {
    TestBed.inject(HttpTestingController, null, { optional: true })?.verify({ ignoreCancelled: true });
  } finally {
    TestBed.resetTestingModule();
  }
});

describe('states of an import', () => {
  it('follows the worker, and tells what can be given up', () => {
    expect(isRunning({ state: 'reading', failure: null })).toBe(true);
    expect(isRunning({ state: 'reading', failure: 'busy' })).toBe(false);
    expect(isRunning({ state: 'checked', failure: null })).toBe(false);
    expect(canGiveUp({ state: 'writing', failure: null })).toBe(false);
    expect(canGiveUp({ state: 'writing', failure: 'unavailable' })).toBe(true);
    expect(canGiveUp({ state: 'completed', failure: null })).toBe(false);
  });

  it('has a text for a code it does not know', () => {
    expect([reasonKey('busy'), reasonKey('new_code')]).toEqual(['imports.reason.busy', 'imports.reason.unknown']);
    expect([lossKey('link_cycle'), lossKey('new_code')]).toEqual(['imports.loss.link_cycle', 'imports.loss.unknown']);
  });
});

describe('mapping form', () => {
  it('sends back the proposal it was filled with', () => {
    const form = mappingForm(DETAIL, PROPOSAL.mapping);
    const input = mappingInput('k2', form, PROPOSAL.mapping.people);
    expect(input.configId).toBe('k2');
    expect(input.projects).toEqual({ '10': { key: 'SUP', name: 'Support' } });
    expect(input.mapping.types).toEqual(PROPOSAL.mapping.types);
    expect(input.mapping.fields).toEqual({ f1: { action: 'create' }, f2: { action: 'ignore' }, f3: { action: 'start_date' } });
    expect(input.mapping.priorities).toEqual({ Major: 'high' });
    expect(input.mapping.people).toEqual({ p1: 'm1' });
  });

  it('writes a field as one value, and reads it back', () => {
    expect(fieldValue({ action: 'map', fieldId: 'y1' })).toBe('map:y1');
    expect(fieldMapping('map:y1')).toEqual({ action: 'map', fieldId: 'y1' });
    expect(fieldValue(undefined)).toBe('ignore');
  });

  it('keeps the statuses another type also has, finds the others by name, and asks for the rest', () => {
    const form = mappingForm(DETAIL, PROPOSAL.mapping);
    const statuses = form.controls.types.controls['t1'].controls.statuses;
    adaptStatuses(form, DETAIL.catalog, 't1', PROPOSAL.types[1]);
    expect(statuses.value).toEqual({ s1: 'd1', s2: 'd3' });
    adaptStatuses(form, DETAIL.catalog, 't1', { ...PROPOSAL.types[1], statuses: [DOING] });
    expect(statuses.value).toEqual({ s1: '', s2: '' });
    expect(form.invalid).toBe(true);
  });

  it('starts from the mapping saved for the configuration, else from the proposal', () => {
    const mapping = { ...PROPOSAL.mapping, people: {} };
    const saved = at({}, { configId: 'k2', mapping });
    expect(startingMapping(saved, 'k2', PROPOSAL)).toBe(mapping);
    expect(startingMapping(saved, 'k1', PROPOSAL)).toBe(PROPOSAL.mapping);
  });

  it('names its controls as the API does', () => {
    expect(Object.keys(controlsByPath(mappingForm(DETAIL, PROPOSAL.mapping)))).toEqual([
      'projects.10.mode', 'projects.10.key', 'projects.10.name', 'projects.10.projectId',
      'types.t1', 'types.t1.statuses.s1', 'types.t1.statuses.s2', 'fields.f1', 'fields.f2', 'fields.f3',
    ]);
  });
});

describe('projectKey', () => {
  it('makes a valid key of the name a project has at its source', () => {
    for (const [given, expected] of [
      ['SUP', 'SUP'],
      ['web-shop', 'WEBSHOP'],
      ['2026-été_mobile-app', 'ETEMOBILEA'],
      ['x', ''],
      ['123', ''],
    ]) {
      expect(projectKey(given)).toBe(expected);
    }
  });
});

describe('ImportsTab', () => {
  it('lists the imports and follows the one under way', async () => {
    const { answer, show, text, poll } = setup();
    const page = await show(ImportsTab);
    await answer('GET', IMPORTS, { items: [{ ...ITEM, state: 'reading' }, { ...ITEM, id: 'i2', state: 'writing', failure: 'busy', requestedBy: null }] });
    const cells = Array.from(page.querySelectorAll('td')).map(text);
    expect(cells[0]).toBe('Support (SUP)https://acme.example');
    expect(cells[1]).toBe('Reading the source');
    expect(cells[2]).toBe('1,200');
    expect(cells[3]).toContain('Ana Silva');
    expect(cells[7]).toContain('Stopped: needs your attention');
    expect(cells[7]).toContain(text(page.querySelector('.stopped + .secondary')));
    expect(cells[9]).toContain('A former member');
    expect(page.querySelector('td a')?.getAttribute('href')).toBe('/admin/import/i1');
    expect(await axeViolations(page)).toEqual([]);

    poll();
    await answer('GET', IMPORTS, { items: [ITEM] });
    expect(text(page.querySelectorAll('td')[1])).toBe('To map');
    // Nothing moves by itself any more: it is not read again.
    poll();
  });

  it('says when there is none, or that it could not be read', async () => {
    const { answer, show, text, button, click } = setup();
    const page = await show(ImportsTab);
    await answer('GET', IMPORTS, refused(500, 'internal'), 500);
    await click(button(page, 'Retry') ?? page.querySelector('ui-error-state button'));
    await answer('GET', IMPORTS, { items: [] });
    expect(text(page.querySelector('ui-empty-state'))).toContain('No import');
  });
});

describe('ImportNewPage', () => {
  it('adds a connection, tests it, and creates the import of the projects chosen', async () => {
    const { answer, show, text, click, button, type, dialog, next, settle } = setup();
    const navigate = vi.spyOn(TestBed.inject(Router), 'navigate').mockResolvedValue(true);
    const page = await show(ImportNewPage);
    await answer('GET', CONNECTIONS, { items: [] });
    expect(text(page)).toContain('No connection yet');

    await click(button(page, 'Add a connection'));
    await click(button(dialog(), 'Save and test'));
    expect(dialog().querySelectorAll('mat-error')).toHaveLength(4);
    const [name, site, login, token] = Array.from(dialog().querySelectorAll('input'));
    await type(name, ' Support Jira ');
    await type(site, 'https://acme.example');
    await type(login, 'ana@acme.example');
    await type(token, 'a-token');
    expect(token.type).toBe('password');
    expect(await axeViolations(dialog())).toEqual([]);
    await click(button(dialog(), 'Save and test'));
    const refusedOnce = await answer('POST', CONNECTIONS, refused(400, 'validation_failed', [{ field: 'site', code: 'format' }]), 400);
    expect(refusedOnce.headers.get('Idempotency-Key')).toBeTruthy();
    expect(text(dialog().querySelector('mat-error'))).toBe('The format is invalid.');
    await type(site, 'https://acme.example/');
    await click(button(dialog(), 'Save and test'));
    const created = await answer('POST', CONNECTIONS, CONNECTION, 201);
    expect(created.body).toEqual({ system: 'jira', name: 'Support Jira', site: 'https://acme.example/', login: 'ana@acme.example', token: 'a-token' });

    await answer('GET', `${CONNECTIONS}/c1/projects`, {
      account: 'Ana Silva',
      items: [{ id: '10', key: 'SUP', name: 'Support' }, { id: '11', key: 'WEB', name: 'Website' }],
    });
    await answer('GET', CONNECTIONS, { items: [CONNECTION] });
    expect(text(page)).toContain('Support Jira: signed in as Ana Silva.');
    expect(document.activeElement).toBe(page.querySelector('#import-step'));
    expect(text(page.querySelector('[aria-current=step]'))).toContain('Projects');
    expect(await axeViolations(page)).toEqual([]);

    const read = button(page, 'Read the tickets')!;
    expect(read.disabled).toBe(true);
    await type(page.querySelector('.filter input'), 'sup');
    expect(page.querySelectorAll('mat-checkbox')).toHaveLength(1);
    await click(page.querySelector('mat-checkbox input'));
    await type(page.querySelector('.filter input'), '');
    expect(text(page.querySelector('[role=status]'))).toBe('Selected: 1 of 20 at most');
    await click(read);
    const request = await next('POST', IMPORTS);
    expect(request.request.body).toEqual({ connectionId: 'c1', projects: [{ id: '10', key: 'SUP', name: 'Support' }] });
    request.flush(at({ state: 'reading' }), { status: 201, statusText: 'Created' });
    await settle();
    expect(navigate).toHaveBeenCalledWith(['/admin/import', 'i1'], { replaceUrl: true });
  });

  it('says why a connection does not work, and changes it without asking for its token again', async () => {
    const { answer, show, text, click, button, dialog } = setup();
    const page = await show(ImportNewPage);
    await answer('GET', CONNECTIONS, { items: [CONNECTION] });
    expect(await axeViolations(page)).toEqual([]);
    await click(button(page, 'Use'));
    await answer('GET', `${CONNECTIONS}/c1/projects`, refused(502, 'import.source_unreachable', [{ field: 'connection', code: 'unauthorized' }]), 502);
    expect(text(page.querySelector('[role=alert]'))).toBe('The source refuses the account or its token: change the connection.');

    await click(page.querySelector('button[aria-label="Change Support Jira"]'));
    expect(text(dialog())).toContain('Leave empty to keep the current one');
    await click(button(dialog(), 'Save and test'));
    const saved = await answer('PUT', `${CONNECTIONS}/c1`, CONNECTION);
    expect(saved.headers.get('If-Match')).toBe('"4"');
    expect(saved.body).not.toHaveProperty('token');
    await answer('GET', `${CONNECTIONS}/c1/projects`, { account: 'Ana Silva', items: [] });
    await answer('GET', CONNECTIONS, { items: [CONNECTION] });
    expect(text(page.querySelector('ui-empty-state'))).toContain('This account sees no project');
    await click(button(page, 'Back'));
    expect(text(page)).toContain('Support Jira');
  });

  it('asks only for a token with OpenProject, and keeps the tool of a connection', async () => {
    const { answer, show, text, click, button, type, field, pick, dialog } = setup();
    const page = await show(ImportNewPage);
    await answer('GET', CONNECTIONS, { items: [] });
    await click(button(page, 'Add a connection'));
    expect(text(dialog())).toContain('Created in the security settings of the Atlassian account');
    await pick(dialog(), 'Tool', 'OpenProject');
    expect(text(dialog())).not.toContain('Email of the Atlassian account');
    expect(text(dialog())).toContain('Created in OpenProject');
    expect(await axeViolations(dialog())).toEqual([]);
    const [name, site, token] = Array.from(dialog().querySelectorAll('input'));
    await type(name, 'Our OpenProject');
    await type(site, 'https://op.example');
    await type(token, 'a-token');
    await click(button(dialog(), 'Save and test'));
    const created: ImportConnection = { ...CONNECTION, system: 'openproject', name: 'Our OpenProject', site: 'https://op.example', login: null };
    const sent = await answer('POST', CONNECTIONS, created, 201);
    expect(sent.body).toEqual({ system: 'openproject', name: 'Our OpenProject', site: 'https://op.example', token: 'a-token' });
    await answer('GET', `${CONNECTIONS}/c1/projects`, { account: 'Ana Silva', items: [] });
    await answer('GET', CONNECTIONS, { items: [created] });
    await click(button(page, 'Back'));
    expect(text(page.querySelector('.connection'))).toContain('OpenProject · https://op.example');

    await click(page.querySelector('button[aria-label="Change Our OpenProject"]'));
    expect(field(dialog(), 'Tool').querySelector('mat-select')!.getAttribute('aria-disabled')).toBe('true');
    await click(button(dialog(), 'Save and test'));
    const saved = await answer('PUT', `${CONNECTIONS}/c1`, created);
    expect(saved.body).toEqual({ system: 'openproject', name: 'Our OpenProject', site: 'https://op.example' });
    await answer('GET', `${CONNECTIONS}/c1/projects`, { account: 'Ana Silva', items: [] });
    await answer('GET', CONNECTIONS, { items: [created] });
  });

  it('deletes a connection once confirmed', async () => {
    const { answer, show, text, click, button, dialog } = setup();
    const page = await show(ImportNewPage);
    await answer('GET', CONNECTIONS, { items: [CONNECTION] });
    await click(page.querySelector('button[aria-label="Delete Support Jira"]'));
    expect(text(dialog())).toContain('“Support Jira”');
    await click(button(dialog(), 'Delete'));
    const deleted = await answer('DELETE', `${CONNECTIONS}/c1`, null, 204);
    expect(deleted.headers.get('If-Match')).toBe('"4"');
    await answer('GET', CONNECTIONS, { items: [] });
    expect(text(page)).toContain('No connection yet');
  });
});

describe('ImportPage: mapping', () => {
  it('shows the proposal for the default configuration, and saves it with the changes', async () => {
    const { answer, click, button, pick, field, openMapping, text, next, settle } = setup();
    const page = await openMapping();
    expect(text(page.querySelector('[aria-current=step]'))).toContain('Mapping');
    expect(text(field(page, 'Project configuration').querySelector('mat-select'))).toBe('Standard');
    expect(text(field(page, 'Type for “Task”').querySelector('mat-select'))).toBe('Task');
    expect(text(page)).toContain('Its values cannot be imported');
    expect(await axeViolations(page)).toEqual([]);

    await pick(page, 'Type for “Task”', 'Bug');
    expect(text(field(page, 'Status for “Waiting”').querySelector('mat-select'))).toBe('Waiting');
    await pick(page, 'Field for “Customer”', 'Client');
    await pick(page, 'Import into', 'An existing project');
    await pick(page, 'Project', 'Operations (OPS)');
    await click(button(page, 'Save and check'));
    const saved = await next('PUT', `${IMPORTS}/i1/mapping`);
    expect(saved.request.headers.get('If-Match')).toBe('"7"');
    expect(saved.request.body).toEqual({
      configId: 'k2',
      projects: { '10': { projectId: 'n1' } },
      mapping: {
        types: { t1: { typeId: 'x2', statuses: { s1: 'd1', s2: 'd3' } } },
        fields: { f1: { action: 'map', fieldId: 'y1' }, f2: { action: 'ignore' }, f3: { action: 'start_date' } },
        priorities: { Major: 'high' },
        people: { p1: 'm1' },
      },
    });
    saved.flush(at({ version: 8 }));
    await settle();
    const checked = await answer('POST', `${IMPORTS}/i1/check`, at({ state: 'checking', version: 9 }));
    expect(checked.headers.get('If-Match')).toBe('"8"');
    expect(text(page.querySelector('#import-step'))).toBe('Checking what will be created…');
    expect(document.activeElement).toBe(page.querySelector('#import-step'));
  });

  it('offers only what each field can become, and no archived project', async () => {
    const { click, field, openMapping, text } = setup();
    const page = await openMapping();
    const offered = async (label: string) => {
      await click(field(page, label).querySelector('.mat-mdc-select-trigger'));
      // Its own panel: the one before it may still be closing.
      const panel = document.getElementById(field(page, label).querySelector('mat-select')!.getAttribute('aria-controls')!)!;
      const offers = Array.from(panel.querySelectorAll('mat-option'));
      const labels = offers.map(text);
      await click(offers[0]);
      return labels;
    };
    expect(await offered('Field for “Customer”')).toEqual(['Leave out', 'Create this field', 'Client']);
    expect(await offered('Field for “Sprint”')).toEqual(['Leave out']);
    expect(await offered('Field for “Begins”')).toEqual(['Leave out', 'Create this field', 'Start date']);
  });

  it('does not send a mapping with a choice missing', async () => {
    const { http, click, button, pick, openMapping, text } = setup();
    const page = await openMapping();
    await pick(page, 'Import into', 'An existing project');
    await click(button(page, 'Save and check'));
    expect(text(page.querySelector('form [role=alert]'))).toContain('Some choices are missing');
    expect(text(page.querySelector('mat-error'))).toBe('This field is required.');
    http.expectNone(`${IMPORTS}/i1/mapping`);
  });

  it('puts what the API refuses on its field, and retries on the version it saved', async () => {
    const { answer, click, button, openMapping, text } = setup();
    const page = await openMapping();
    await click(button(page, 'Save and check'));
    await answer('PUT', `${IMPORTS}/i1/mapping`, refused(400, 'validation_failed', [{ field: 'projects.10.key', code: 'taken' }]), 400);
    expect(text(page.querySelector('mat-error'))).toBe('This value is already used.');

    const key = page.querySelector<HTMLInputElement>('input[formControlName=key]')!;
    key.value = 'SUP2';
    key.dispatchEvent(new Event('input'));
    await click(button(page, 'Save and check'));
    const saved = await answer('PUT', `${IMPORTS}/i1/mapping`, at({ version: 8 }));
    expect(saved.body.projects).toEqual({ '10': { key: 'SUP2', name: 'Support' } });
    await answer('POST', `${IMPORTS}/i1/check`, refused(500, 'internal'), 500);
    await click(button(page, 'Save and check'));
    const again = await answer('PUT', `${IMPORTS}/i1/mapping`, at({ version: 9 }));
    expect(again.headers.get('If-Match')).toBe('"8"');
    await answer('POST', `${IMPORTS}/i1/check`, at({ state: 'checking', version: 10 }));
  });

  it('matches people with active members only, and forgets an emptied one', async () => {
    const { answer, click, button, options, openMapping, text, type, settle } = setup();
    const page = await openMapping();
    const people = page.querySelector('app-import-people')!;
    const names = () => Array.from(people.querySelectorAll('.from')).map(text);
    expect(names()).toEqual(['Former Colleague']);
    await type(people.querySelector('input'), 'camille');
    expect(options().map(text)).toEqual(['Camille Petit · camille@acme.example']);
    await click(options()[0]);
    expect(people.querySelector('input')!.value).toBe('Camille Petit');
    // Still in sight once matched; the others show on demand.
    expect(names()).toEqual(['Former Colleague']);
    await click(button(people, 'All (2)'));
    expect(names()).toEqual(['Bob Martin bob@acme.example', 'Former Colleague']);

    const bob = people.querySelector('input')!;
    await type(bob, '');
    document.body.click();
    await settle();
    bob.dispatchEvent(new Event('blur'));
    await settle();
    await click(button(page, 'Save and check'));
    const saved = await answer('PUT', `${IMPORTS}/i1/mapping`, at({ version: 8 }));
    expect(saved.body.mapping.people).toEqual({ p2: 'm2' });
    await answer('POST', `${IMPORTS}/i1/check`, at({ state: 'checking', version: 9 }));
  });

  it('proposes again for another configuration', async () => {
    const { answer, pick, openMapping, text, field } = setup();
    const page = await openMapping();
    await pick(page, 'Project configuration', 'Support');
    const proposal = await answer('POST', `${IMPORTS}/i1/proposal`, { ...PROPOSAL, mapping: { types: {}, fields: {}, priorities: {}, people: {} } });
    expect(proposal.body).toEqual({ configId: 'k1' });
    await answer('GET', '/api/v1/project-configs/k1/projects', { items: [] });
    expect(field(page, 'Type for “Task”').querySelector('.mat-mdc-select-value-text')).toBeNull();
    expect(text(page.querySelector('app-import-people'))).toContain('Without a member (2)');
  });
});

describe('ImportPage: running', () => {
  const REPORT = {
    created: 1180,
    updated: 0,
    unchanged: 0,
    conflicts: 0,
    conflictTickets: [],
    skipped: 20,
    linked: 340,
    comments: 5400,
    timeEntries: 210,
    files: 75,
    filesLeft: 0,
    newFields: ['Customer'],
    findings: [
      { loss: 'subtask_without_parent', about: '', count: 20, examples: ['SUP-4', 'SUP-9'] },
      { loss: 'field_ignored', about: 'Sprint', count: 900, examples: ['SUP-1'] },
    ],
  };

  it('follows the worker, without moving the focus', async () => {
    const { answer, open, text, poll } = setup();
    const page = await open(at({ state: 'reading', totalCount: 0, canMap: false }));
    expect(text(page.querySelector('#import-step'))).toBe('Reading the tickets…');
    const bar = () => page.querySelector('mat-progress-bar')!;
    expect(bar().getAttribute('mode')).toBe('indeterminate');
    poll();
    await answer('GET', `${IMPORTS}/i1`, at({ state: 'reading', doneCount: 300, canMap: false }));
    expect(bar().getAttribute('aria-valuenow')).toBe('25');
    expect(text(page)).toContain('Tickets: 300 of 1,200.');
    expect(document.activeElement).toBe(document.body);
    expect(await axeViolations(page)).toEqual([]);
  });

  it('shows the report of the dry run, then starts', async () => {
    const { answer, open, text, click, button, poll } = setup();
    const page = await open(at({ state: 'checked' }, { report: REPORT, configId: 'k2', mapping: PROPOSAL.mapping }));
    expect(Array.from(page.querySelectorAll('.count')).map(text)).toEqual([
      'Tickets to create1,180',
      'Tickets left out20',
      'Links to create340',
      'Comments to create5,400',
      'Time entries to create210',
      'Files to copy75',
    ]);
    expect(text(page)).toContain('Fields added to the configuration: Customer');
    expect(Array.from(page.querySelectorAll('.finding')).map(text)).toEqual([
      'Sub-task whose parent is not imported Tickets: 20 (for example SUP-4, SUP-9)',
      'Field not imported: SprintTickets: 900 (for example SUP-1)',
    ]);
    expect(await axeViolations(page)).toEqual([]);
    await click(button(page, 'Start the import'));
    const started = await answer('POST', `${IMPORTS}/i1/start`, at({ state: 'writing', canMap: false, version: 8 }));
    expect(started.headers.get('If-Match')).toBe('"7"');
    expect(button(page, 'Give up')).toBeUndefined();
    poll();
    await answer('GET', `${IMPORTS}/i1`, at(
      { state: 'writing', canMap: false, doneCount: 1200, version: 8 },
      { report: { ...REPORT, files: 15, filesLeft: 60 } },
    ));
    expect(text(page)).toContain('Files to copy: 60.');
    poll();
    await answer('GET', `${IMPORTS}/i1`, at(
      { state: 'completed', canMap: false, version: 9, projects: [{ ...ITEM.projects[0], projectId: 'n9' }] },
      { report: { ...REPORT, findings: [] } },
    ));
    expect(page.querySelector('.projects a')?.getAttribute('href')).toBe('/nodes/n9');
    expect(text(page)).toContain('Tickets created');
    expect(text(page)).toContain('Everything can be represented here.');
    expect(page.querySelectorAll('.tick')).toHaveLength(5);
    expect(await axeViolations(page)).toEqual([]);
  });

  it('goes back to the mapping that was saved', async () => {
    const { open, click, button, answerMapping, field, text } = setup();
    const mapping = { ...PROPOSAL.mapping, types: { t1: { typeId: 'x2', statuses: { s1: 'd1', s2: 'd3' } } } };
    const page = await open(at({ state: 'checked' }, { report: REPORT, configId: 'k1', mapping }));
    await click(button(page, 'Change the mapping'));
    await answerMapping('k1');
    expect(text(field(page, 'Type for “Task”').querySelector('mat-select'))).toBe('Bug');
  });

  it('says why it stopped, and resumes', async () => {
    const { http, answer, open, text, click, button, poll } = setup();
    const page = await open(at({ state: 'writing', failure: 'config_draft', canMap: true }));
    expect(text(page.querySelector('[role=alert]'))).toContain('The configuration has an unpublished draft');
    expect(button(page, 'Change the mapping')).toBeDefined();
    poll();
    http.expectNone(`${IMPORTS}/i1`);
    await click(button(page, 'Resume'));
    await answer('POST', `${IMPORTS}/i1/resume`, refused(412, 'precondition_failed'), 412);
    await answer('GET', `${IMPORTS}/i1`, at({ state: 'writing', failure: 'busy', canMap: false, version: 8 }));
    await click(button(page, 'Resume'));
    const resumed = await answer('POST', `${IMPORTS}/i1/resume`, at({ state: 'writing', canMap: false, version: 9 }));
    expect(resumed.headers.get('If-Match')).toBe('"8"');
    expect(text(page.querySelector('#import-step'))).toBe('Creating the projects and tickets…');
  });

  it('is given up once confirmed', async () => {
    const { answer, open, text, click, button, dialog } = setup();
    const navigate = vi.spyOn(TestBed.inject(Router), 'navigate').mockResolvedValue(true);
    const page = await open(at({ state: 'writing', failure: 'unavailable', canMap: false }));
    await click(button(page, 'Give up'));
    expect(text(dialog())).toContain('The tickets already created stay');
    await click(button(dialog(), 'Give up'));
    await answer('DELETE', `${IMPORTS}/i1`, null, 204);
    expect(navigate).toHaveBeenCalledWith(['/admin/import']);
  });
});

describe('an import run again', () => {
  const COUNTS = { created: 3, updated: 12, conflicts: 2, skipped: 1 };
  const SINCE = '2027-01-05T09:30:00Z';
  const again = (change: Partial<Import> = {}, more: Partial<ImportDetail> = {}) =>
    at(
      {
        id: 'i1',
        previousId: 'i0',
        projects: [
          { ...ITEM.projects[0], projectId: 'n1', since: SINCE, target: { projectId: 'n1', key: null, name: null } as never },
        ],
        ...change,
      },
      { configId: 'k2', mapping: { ...PROPOSAL.mapping, people: {} }, ...more },
    );
  const REPORT = {
    created: 3,
    updated: 12,
    unchanged: 5,
    conflicts: 1201,
    conflictTickets: [
      { externalKey: 'SUP-4', key: 'SUP-4' },
      { externalKey: 'SUP-9', key: 'OPS-41' },
    ],
    skipped: 1,
    linked: 0,
    comments: 7,
    timeEntries: 0,
    files: 0,
    filesLeft: 0,
    newFields: [],
    findings: [{ loss: 'type_kept', about: '', count: 1, examples: ['SUP-7'] }],
  };

  it('lists what each import did, and starts one again', async () => {
    const { answer, show, text, click } = setup();
    const navigate = vi.spyOn(TestBed.inject(Router), 'navigate').mockResolvedValue(true);
    const page = await show(ImportsTab);
    await answer('GET', IMPORTS, {
      items: [
        { ...ITEM, id: 'i2', previousId: 'i1', state: 'completed', counts: COUNTS },
        { ...ITEM, state: 'completed', counts: { created: 1180, updated: 0, conflicts: 0, skipped: 0 } },
        { ...ITEM, id: 'i3' },
      ],
    });
    const rows = Array.from(page.querySelectorAll('tr[mat-row]'));
    const results = (row: Element) => Array.from(row.querySelectorAll('.result li')).map(text);
    expect(text(rows[0].querySelector('td'))).toContain('Run again');
    expect(results(rows[0])).toEqual(['Created: 3', 'Updated: 12', 'Conflicts: 2', 'Left out: 1']);
    expect(results(rows[1])).toEqual(['Created: 1,180']);
    expect(results(rows[2])).toEqual([]);
    expect(rows[2].querySelector('button')).toBeNull();
    expect(await axeViolations(page)).toEqual([]);

    const button = rows[1].querySelector('button')!;
    expect(button.getAttribute('aria-label')).toBe('Import Support (SUP) again');
    await click(button);
    await answer('POST', `${IMPORTS}/i1/again`, refused(409, 'import.already_running'), 409);
    expect(text(page.querySelector('[role=alert]'))).toContain('already being imported again');
    await click(button);
    await answer('POST', `${IMPORTS}/i1/again`, again({ id: 'i4', state: 'reading' }), 201);
    expect(page.querySelector('[role=alert]')).toBeNull();
    expect(navigate).toHaveBeenCalledWith(['/admin/import', 'i4']);
  });

  it('starts from the last choices, stays in its project, and asks for the rule', async () => {
    const { openMapping, answer, text, click, button, field, options } = setup();
    const page = await openMapping(again());
    expect(text(page)).toContain('It starts from the choices of the previous import.');
    expect(text(page)).toContain('Only the tickets created or changed at the source since Jan 5, 2027');
    expect(page.querySelector('.hint a')?.getAttribute('href')).toBe('/admin/import/i0');
    // The proposal holds the last choices, and what is new.
    expect(field(page, 'Import into')).toBeUndefined();
    const project = Array.from(page.querySelectorAll('mat-select')).find((s) => text(s) === 'Operations (OPS)');
    expect(project).toBeDefined();
    await click(project!.querySelector('.mat-mdc-select-trigger'));
    expect(options()).toHaveLength(1);
    await click(options()[0]);

    const radios = Array.from(page.querySelectorAll('mat-radio-button'));
    expect(radios.map((r) => r.classList.contains('mat-mdc-radio-checked'))).toEqual([true, false, false]);
    expect(await axeViolations(page)).toEqual([]);
    await click(radios[2].querySelector('input'));
    await click(button(page, 'Save and check'));
    const saved = await answer('PUT', `${IMPORTS}/i1/mapping`, again({ version: 8 }));
    expect(saved.body).toMatchObject({ conflictRule: 'overwrite', projects: { '10': { projectId: 'n1' } }, mapping: { people: { p1: 'm1' } } });
    await answer('POST', `${IMPORTS}/i1/check`, again({ state: 'checking', version: 9 }));
  });

  it('does not ask for a rule the first time', async () => {
    const { openMapping } = setup();
    const page = await openMapping();
    expect(page.querySelector('mat-radio-group')).toBeNull();
  });

  it('reports the tickets changed on both sides, and what becomes of them', async () => {
    const { open, text, button, click, answer } = setup();
    const navigate = vi.spyOn(TestBed.inject(Router), 'navigate').mockResolvedValue(true);
    const page = await open(again({ state: 'completed', conflictRule: 'report', counts: COUNTS }, { report: REPORT }));
    expect(Array.from(page.querySelectorAll('.count')).map(text).slice(0, 5)).toEqual([
      'Tickets created3',
      'Tickets updated12',
      'Tickets without a new value5',
      'Conflicts1,201',
      'Tickets left out1',
    ]);
    const conflicts = page.querySelector('[aria-labelledby="import-both-sides"]')!;
    expect(text(conflicts)).toContain('the next import will report them again');
    expect(Array.from(conflicts.querySelectorAll('a')).map((a) => [text(a), a.getAttribute('href')])).toEqual([
      ['SUP-4', '/issues/SUP-4'],
      ['SUP-9 (here OPS-41)', '/issues/OPS-41'],
    ]);
    expect(text(conflicts)).toContain('And 1,199 more.');
    expect(text(page)).toContain('Its sub-tickets cannot stay under its new type: not updated');
    expect(await axeViolations(page)).toEqual([]);

    await click(button(page, 'Import again'));
    await answer(
      'POST',
      `${IMPORTS}/i1/again`,
      refused(409, 'import.source_unreachable', [{ field: 'connection', code: 'connection_missing' }]),
      409,
    );
    expect(text(page.querySelector('[role=alert]'))).toContain('No connection leads to this site any more');
    await click(button(page, 'Import again'));
    await answer('POST', `${IMPORTS}/i1/again`, again({ id: 'i5', state: 'reading' }), 201);
    expect(navigate).toHaveBeenCalledWith(['/admin/import', 'i5']);
  });

  it('says in the dry run what the rule will do', async () => {
    const { open, text } = setup();
    const page = await open(again({ state: 'checked', conflictRule: 'overwrite' }, { report: REPORT }));
    expect(text(page)).toContain('They will take the values of the source.');
    expect(text(page)).toContain('Tickets to update12');
  });
});
