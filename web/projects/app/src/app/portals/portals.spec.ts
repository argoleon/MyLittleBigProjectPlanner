/**
 * Tests of the portal administration (L13-US01), the API mocked at the HTTP
 * level and the real translations: the rules of the settings, the portals
 * list, creation with a suggested address, the settings page (publish,
 * unpublish, delete) and its General tab (visibility and options, address
 * fixed while published, project fixed with request types, saving with the
 * version, errors); the request types (L13-US02): the rules of their forms,
 * the list reordered, the editor (required fields locked, fields offered
 * per type, labels, removal) and the public status labels; the
 * invitations (L13-US04): list, invite, send again, revoke, internal
 * portals; accessibility.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { MatDialog } from '@angular/material/dialog';
import { provideRouter, withComponentInputBinding } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { Node, Portal, PortalInvitation, PortalStatusLabel, RequestType, RequestTypeOption, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { PortalGeneralTab } from './portal-general-tab';
import { PortalInvitationsTab, invitationActions } from './portal-invitations-tab';
import { PortalRequestTypesTab } from './portal-request-types-tab';
import { PortalSettingsPage } from './portal-settings-page';
import { PortalsPage } from './portals-page';
import { allowsAnonymous, allowsSelfSignup, bodyOf, generalValueOf, sameValue, slugFromName } from './portals';
import { addable, fieldsBody, newRow, refKey, reorderedIds, rowsFor, shownCount } from './request-types';

const PROJECT_ID = '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7a01';
const OTHER_ID = '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7a02';
const SUPPORT: Portal = {
  id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7d01',
  name: 'IT support',
  slug: 'it-support',
  path: '/portal/it-support',
  project: { id: PROJECT_ID, key: 'SUP', name: 'Support', archived: false },
  visibility: 'public',
  anonymousEnabled: true,
  selfSignupEnabled: true,
  published: false,
  publishedAt: null,
  createdAt: '2026-12-07T09:00:00Z',
  requestTypeCount: 0,
  version: 3,
  brandColor: null,
  welcomeTranslations: {},
  logo: null,
  rateLimitPerMinute: null,
  defaultRateLimitPerMinute: 300,
  tenantRateLimitPerMinute: 1000,
};
const SUPPLIERS: Portal = {
  ...SUPPORT,
  id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7d02',
  name: 'Suppliers',
  slug: 'suppliers',
  path: '/portal/suppliers',
  visibility: 'invitation_only',
  anonymousEnabled: false,
  selfSignupEnabled: false,
  published: true,
  publishedAt: '2026-12-07T10:00:00Z',
};

function project(id: string, key: string, name: string, archived = false): Node {
  return {
    id,
    key,
    name,
    archived,
    type: 'project',
    confidential: false,
    description: '',
    objectives: '',
    health: 'on_track',
    owners: [],
    parents: [],
    version: 1,
  };
}
const PROJECTS = {
  items: [project(PROJECT_ID, 'SUP', 'Support'), project(OTHER_ID, 'OPS', 'Operations'), project('archived', 'OLD', 'Old', true)],
  nextCursor: null,
};

function problem(status: number, code: string, errors: object[] = []) {
  return { type: `urn:mlbpp:problem:${code}`, title: code, status, code, errors };
}

function setup(routes = [] as Parameters<typeof provideRouter>[0]) {
  localStorage.clear();
  TestBed.configureTestingModule({
    providers: [provideRouter(routes, withComponentInputBinding()), provideApi(), provideHttpClientTesting(), provideI18nTesting(), provideMaterialDefaults()],
  });
  const http = TestBed.inject(HttpTestingController);
  const settle = async () => {
    for (let i = 0; i < 3; i++) {
      await new Promise((resolve) => setTimeout(resolve, 10));
      TestBed.tick();
    }
  };
  const reply = async (match: (url: string, method: string) => boolean, body: object | null, status = 200): Promise<TestRequest> => {
    let request: TestRequest | undefined;
    for (let i = 0; i < 50 && !request; i++) {
      [request] = http.match((r) => match(r.urlWithParams, r.method));
      if (!request) await new Promise((resolve) => setTimeout(resolve, 20));
    }
    if (!request) throw new Error(`no matching request among ${http.match(() => true).map((r) => `${r.request.method} ${r.request.urlWithParams}`).join(', ') || 'none'}`);
    request.flush(body, { status, statusText: status < 400 ? 'OK' : 'Error' });
    await settle();
    return request;
  };
  const root = () => document.body;
  const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim();
  const click = async (element: Element | null) => {
    if (!element) throw new Error('nothing to click');
    (element as HTMLElement).click();
    await settle();
  };
  const type = async (input: Element | null, value: string) => {
    const field = input as HTMLInputElement;
    field.value = value;
    field.dispatchEvent(new Event('input'));
    await settle();
  };
  const dialog = () => Array.from(root().querySelectorAll('mat-dialog-container')).at(-1) ?? root();
  const closed = async () => {
    await new Promise((resolve) => setTimeout(resolve, 200));
    await settle();
  };
  const button = (label: string, scope: Element = root()) =>
    Array.from(scope.querySelectorAll('button, a')).find((b) => text(b)?.replace(/^(add|open_in_new) /, '') === label) ?? null;
  return { http, settle, reply, root, text, click, type, dialog, closed, button };
}

const isPortals = (url: string, method: string) => url === '/api/v1/portals' && method === 'GET';
const isProjects = (url: string) => url.startsWith('/api/v1/nodes?') && url.includes('type=project');
const isPortal = (id: string, method = 'GET') => (url: string, m: string) => url === `/api/v1/portals/${id}` && m === method;

describe('portal rules', () => {
  it('suggests an address from the name', () => {
    expect(slugFromName('Support informatique')).toBe('support-informatique');
    expect(slugFromName("  Demandes d'accès — RH  ")).toBe('demandes-d-acces-rh');
    expect(slugFromName('Œuvres & Co.')).toBe('oeuvres-co');
    expect(slugFromName('***')).toBe('');
    const long = slugFromName(`${'word '.repeat(20)}end`);
    expect(long.length).toBeLessThanOrEqual(40);
    expect(long.endsWith('-')).toBe(false);
  });

  it('allows anonymous requests on public portals, self sign-up on public and authenticated ones', () => {
    expect(['public', 'authenticated', 'internal', 'invitation_only'].map((v) => allowsAnonymous(v as Portal['visibility']))).toEqual([
      true,
      false,
      false,
      false,
    ]);
    expect(['public', 'authenticated', 'internal', 'invitation_only'].map((v) => allowsSelfSignup(v as Portal['visibility']))).toEqual([
      true,
      true,
      false,
      false,
    ]);
  });

  it('saves trimmed values with the options the visibility does not allow turned off', () => {
    const value = { ...generalValueOf(SUPPORT), name: ' IT support ', visibility: 'internal' as const };
    expect(bodyOf(value)).toEqual({
      name: 'IT support',
      slug: 'it-support',
      projectId: PROJECT_ID,
      visibility: 'internal',
      anonymousEnabled: false,
      selfSignupEnabled: false,
      rateLimitPerMinute: null,
    });
    expect(sameValue(generalValueOf(SUPPORT), { ...generalValueOf(SUPPORT), name: 'IT support ' })).toBe(true);
    expect(sameValue(generalValueOf(SUPPORT), { ...generalValueOf(SUPPORT), slug: 'help' })).toBe(false);
  });
});

describe('PortalsPage', () => {
  async function open(answer: object, status = 200) {
    const kit = setup([{ path: 'portals/:id/general', children: [] }]);
    const fixture = TestBed.createComponent(PortalsPage);
    await kit.settle();
    await kit.reply(isPortals, answer, status);
    return { ...kit, fixture };
  }

  afterEach(() => {
    TestBed.inject(MatDialog).closeAll();
    TestBed.inject(HttpTestingController).verify();
  });

  it('lists the portals with their project, access and state', async () => {
    const { root, text, fixture } = await open({ items: [SUPPORT, SUPPLIERS] });
    const rows = Array.from(root().querySelectorAll('tr[mat-row]')).map((row) =>
      Array.from(row.querySelectorAll('td')).map((cell) => text(cell)),
    );
    expect(rows).toEqual([
      ['IT support/portal/it-support', 'Support (SUP)', 'Public', 'Draft'],
      ['Suppliers/portal/suppliers', 'Support (SUP)', 'Invitation only', 'Published'],
    ]);
    expect(root().querySelector('a.name')?.getAttribute('href')).toBe(`/portals/${SUPPORT.id}/general`);
    expect(await axeViolations(fixture.nativeElement)).toEqual([]);
  });

  it('says when there is no portal yet, and when they cannot be read', async () => {
    const empty = await open({ items: [] });
    expect(empty.text(empty.root().querySelector('ui-empty-state'))).toContain('No portal yet');
    TestBed.resetTestingModule();
    const failed = await open(problem(403, 'forbidden'), 403);
    expect(failed.text(failed.root().querySelector('ui-error-state'))).toContain('You are not allowed');
  });

  it('creates a draft with an address suggested from its name, and shows an address taken', async () => {
    const { button, click, type, reply, dialog, text, closed } = await open({ items: [] });
    await click(button('New portal'));
    await reply((url) => isProjects(url), PROJECTS);
    expect(text(dialog().querySelector('h2'))).toBe('New portal');
    // Only live projects are offered.
    await click(dialog().querySelector('mat-select'));
    const options = Array.from(document.querySelectorAll('mat-option')).map((o) => text(o));
    expect(options).toEqual(['Support (SUP)', 'Operations (OPS)']);
    await click(document.querySelectorAll('mat-option')[1]);
    expect(await axeViolations(dialog())).toEqual([]);

    const [name, slug] = Array.from(dialog().querySelectorAll('input'));
    await type(name, 'Support informatique');
    expect((slug as HTMLInputElement).value).toBe('support-informatique');
    // Typed by hand, the address no longer follows the name.
    await type(slug, 'help');
    await type(name, 'Help desk');
    expect((slug as HTMLInputElement).value).toBe('help');

    await click(dialog().querySelector('button[type="submit"]'));
    const refused = await reply(
      (url, method) => url === '/api/v1/portals' && method === 'POST',
      problem(409, 'portal.slug_taken', [{ field: 'slug', code: 'taken' }]),
      409,
    );
    expect(refused.request.body).toEqual({ name: 'Help desk', slug: 'help', projectId: OTHER_ID });
    expect(refused.request.headers.get('Idempotency-Key')).toBeTruthy();
    expect(text(dialog().querySelector('mat-error'))).toBe('This value is already used.');

    await type(slug, 'help-desk');
    await click(dialog().querySelector('button[type="submit"]'));
    await reply((url, method) => url === '/api/v1/portals' && method === 'POST', { ...SUPPORT, slug: 'help-desk' }, 201);
    await closed();
  });

  it('checks the address before sending it', async () => {
    const { button, click, type, reply, dialog, text, http } = await open({ items: [] });
    await click(button('New portal'));
    await reply((url) => isProjects(url), PROJECTS);
    const [name, slug] = Array.from(dialog().querySelectorAll('input'));
    await type(name, 'Help');
    await type(slug, 'Help Desk');
    await click(dialog().querySelector('button[type="submit"]'));
    expect(Array.from(dialog().querySelectorAll('mat-error')).map((e) => text(e))).toContain(
      '2 to 40 lower-case letters, digits and single hyphens, not at either end.',
    );
    expect(http.match((r) => r.method === 'POST')).toEqual([]);
  });
});

describe('PortalSettingsPage', () => {
  async function open(portal: Portal | null, tab = 'general') {
    const kit = setup([
      {
        path: 'portals/:id',
        component: PortalSettingsPage,
        children: [
          { path: 'general', component: PortalGeneralTab },
        ],
      },
      { path: 'portals', children: [] },
    ]);
    const harness = await RouterTestingHarness.create();
    await harness.navigateByUrl(`/portals/${SUPPORT.id}/${tab}`);
    if (portal) await kit.reply(isPortal(SUPPORT.id), portal);
    else await kit.reply(isPortal(SUPPORT.id), problem(404, 'not_found'), 404);
    if (portal && tab === 'general') await kit.reply((url) => isProjects(url), PROJECTS);
    const form = () => kit.root().querySelector('app-portal-general-tab form');
    const toggles = () => Array.from(kit.root().querySelectorAll<HTMLButtonElement>('mat-slide-toggle button[role="switch"]'));
    const radio = (visibility: string) =>
      kit.root().querySelector<HTMLInputElement>(`mat-radio-button[data-visibility="${visibility}"] input`);
    return { ...kit, harness, form, toggles, radio };
  }

  afterEach(() => {
    TestBed.inject(MatDialog).closeAll();
    TestBed.inject(HttpTestingController).verify();
  });

  it('shows the portal, its tabs and its General settings', async () => {
    const { root, text, toggles, radio, harness } = await open(SUPPORT);
    expect(text(root().querySelector('h1'))).toBe('IT support');
    expect(Array.from(root().querySelector('.facts')!.children).map((fact) => text(fact))).toEqual([
      'Draft',
      'Target project: Support (SUP)',
      '/portal/it-support',
    ]);
    expect(Array.from(root().querySelectorAll('a[mat-tab-link]')).map((t) => text(t))).toEqual([
      'General',
      'Request types',
      'Invitations',
      'Appearance',
      'Emails',
    ]);
    const preview = root().querySelector('a[target="_blank"]');
    expect(preview?.getAttribute('href')).toBe('/portal/it-support');
    expect(text(preview)).toBe('open_in_new Preview the portal (opens in a new window)');
    expect(radio('public')?.checked).toBe(true);
    expect(toggles().map((t) => [t.getAttribute('aria-checked'), t.disabled])).toEqual([
      ['true', false],
      ['true', false],
    ]);
    expect(await axeViolations(harness.routeNativeElement!.parentElement!)).toEqual([]);
  });

  it('turns off and disables the options a visibility does not allow, and saves with the version', async () => {
    const { root, click, toggles, radio, reply, text, form } = await open(SUPPORT);
    await click(radio('authenticated'));
    expect(toggles().map((t) => [t.getAttribute('aria-checked'), t.disabled])).toEqual([
      ['false', true],
      ['true', false],
    ]);
    expect(text(root().querySelector('#portal-anonymous-hint'))).toBe('Only a public portal accepts requests without an account.');
    await click(radio('internal'));
    expect(toggles().map((t) => [t.getAttribute('aria-checked'), t.disabled])).toEqual([
      ['false', true],
      ['false', true],
    ]);
    expect(text(root().querySelector('.unsaved'))).toBe('Unsaved changes');

    await click(form()!.querySelector('button[type="submit"]'));
    const saved = await reply(isPortal(SUPPORT.id, 'PUT'), {
      ...SUPPORT,
      visibility: 'internal',
      anonymousEnabled: false,
      selfSignupEnabled: false,
      version: 4,
    });
    expect(saved.request.headers.get('If-Match')).toBe('"3"');
    expect(saved.request.body).toEqual({
      name: 'IT support',
      slug: 'it-support',
      projectId: PROJECT_ID,
      visibility: 'internal',
      anonymousEnabled: false,
      selfSignupEnabled: false,
      rateLimitPerMinute: null,
    });
    expect(text(root().querySelector('app-portal-general-tab [role="status"]'))).toBe('The portal settings are saved.');
    expect(root().querySelector('.unsaved')).toBeNull();
    // Public again: the options can be turned on.
    await click(radio('public'));
    expect(toggles().map((t) => t.disabled)).toEqual([false, false]);
  });

  it('shows the errors of a save on their fields, or above the form', async () => {
    const { click, reply, text, form, type, root } = await open(SUPPORT);
    await type(form()!.querySelector('input[formcontrolname="name"]'), 'Help');
    await click(form()!.querySelector('button[type="submit"]'));
    await reply(isPortal(SUPPORT.id, 'PUT'), problem(409, 'portal.slug_taken', [{ field: 'slug', code: 'taken' }]), 409);
    expect(text(form()!.querySelector('mat-error'))).toBe('This value is already used.');

    // Changed, the address is sent again.
    await type(form()!.querySelector('input[formcontrolname="slug"]'), 'help');
    await click(form()!.querySelector('button[type="submit"]'));
    await reply(isPortal(SUPPORT.id, 'PUT'), problem(412, 'precondition_failed'), 412);
    expect(text(root().querySelector('app-portal-general-tab [role="alert"]'))).toContain('changed this item in the meantime');
  });

  it('publishes a draft, fixing its address, and unpublishes it after confirmation', async () => {
    const { root, click, reply, text, button, dialog, closed, form } = await open(SUPPORT);
    expect(button('Delete')).not.toBeNull();
    await click(button('Publish'));
    const published = await reply(
      (url, method) => url === `/api/v1/portals/${SUPPORT.id}/publication` && method === 'PUT',
      { ...SUPPORT, published: true, publishedAt: '2026-12-07T11:00:00Z', version: 4 },
    );
    expect(published.request.headers.get('If-Match')).toBe('"3"');
    expect(published.request.body).toEqual({ published: true });
    expect(text(root().querySelector('.facts app-portal-state-chip'))).toBe('Published');
    expect(text(root().querySelector('.header + [role="status"]'))).toBe('The portal is published: requesters can reach it.');
    expect((form()!.querySelector('input[formcontrolname="slug"]') as HTMLInputElement).disabled).toBe(true);
    expect(text(form()!.querySelector('mat-hint'))).toBe('Fixed while the portal is published.');
    // A published portal is not deleted.
    expect(button('Delete')).toBeNull();

    await click(button('Unpublish'));
    expect(text(dialog().querySelector('h2'))).toBe('Unpublish IT support?');
    await click(button('Unpublish', dialog()));
    await closed();
    const unpublished = await reply(
      (url, method) => url === `/api/v1/portals/${SUPPORT.id}/publication` && method === 'PUT',
      { ...SUPPORT, version: 5 },
    );
    expect(unpublished.request.headers.get('If-Match')).toBe('"4"');
    expect(unpublished.request.body).toEqual({ published: false });
    expect((form()!.querySelector('input[formcontrolname="slug"]') as HTMLInputElement).disabled).toBe(false);
  });

  it('says why publishing failed', async () => {
    const { root, click, reply, text, button } = await open(SUPPORT);
    await click(button('Publish'));
    await reply(
      (url, method) => url === `/api/v1/portals/${SUPPORT.id}/publication` && method === 'PUT',
      problem(409, 'node.archived'),
      409,
    );
    expect(text(root().querySelector('.header + [role="alert"]'))).toContain('archived');
  });

  it('deletes an unpublished portal after confirmation', async () => {
    const { click, reply, text, button, dialog, closed } = await open(SUPPORT);
    await click(button('Delete'));
    expect(text(dialog().querySelector('h2'))).toBe('Delete IT support?');
    await click(button('Delete', dialog()));
    await closed();
    const deleted = await reply(isPortal(SUPPORT.id, 'DELETE'), null, 204);
    expect(deleted.request.headers.get('If-Match')).toBe('"3"');
  });

  it('keeps the project of a portal that has request types', async () => {
    const { form, text } = await open({ ...SUPPORT, requestTypeCount: 2 });
    const project = form()!.querySelector('mat-select[formcontrolname="projectId"]')!;
    expect(project.getAttribute('aria-disabled')).toBe('true');
    expect(text(project.closest('mat-form-field')!.querySelector('mat-hint'))).toBe('The portal has request types: its project stays.');
  });

  it('sets the portal\'s own request limit, within bounds, or leaves the default', async () => {
    const { click, reply, text, form, type } = await open({ ...SUPPORT, rateLimitPerMinute: 120 });
    const limit = form()!.querySelector<HTMLInputElement>('input[formcontrolname="rateLimitPerMinute"]')!;
    expect(limit.value).toBe('120');
    const field = limit.closest('mat-form-field')!;
    expect(text(field.querySelector('mat-hint'))).toBe(
      'Empty: 300 per minute (the default). All the portals of the organization share at most 1000 requests per minute.',
    );
    await type(limit, '0');
    await click(form()!.querySelector('button[type="submit"]'));
    expect(text(field.querySelector('mat-error'))).toBe('Between 1 and 100000.');

    await type(limit, '');
    await click(form()!.querySelector('button[type="submit"]'));
    const saved = await reply(isPortal(SUPPORT.id, 'PUT'), { ...SUPPORT, version: 4 });
    expect((saved.request.body as { rateLimitPerMinute: unknown }).rateLimitPerMinute).toBeNull();
    expect(limit.value).toBe('');
  });

  it('shows a portal that cannot be read', async () => {
    const missing = await open(null);
    expect(missing.root().querySelector('ui-error-state')).not.toBeNull();
  });
});

const TASK = '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7b01';
const BUG = '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7b02';
const EPIC = '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7b03';
const APPLICATION = '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7c01';
const NOTES = '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7c02';
const GONE = '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7c03';
const BUILTINS: RequestTypeOption['fields'] = [
  { builtin: 'summary', label: 'Summary', requiredByConfiguration: true },
  { builtin: 'description', label: 'Description', requiredByConfiguration: false },
  { builtin: 'priority', label: 'Priority', requiredByConfiguration: false },
  { builtin: 'due_date', label: 'Due date', requiredByConfiguration: false },
];
const OPTIONS: { issueTypes: RequestTypeOption[] } = {
  issueTypes: [
    { id: EPIC, label: 'Epic', icon: 'bolt', color: 'epic', offerable: false, fields: [] },
    { id: TASK, label: 'Task', icon: 'task_alt', color: 'task', offerable: true, fields: BUILTINS },
    {
      id: BUG,
      label: 'Bug',
      icon: 'bug_report',
      color: 'bug',
      offerable: true,
      fields: [
        ...BUILTINS,
        { fieldId: APPLICATION, label: 'Application', kind: 'single_select', requiredByConfiguration: true },
        { fieldId: NOTES, label: 'Notes', kind: 'short_text', requiredByConfiguration: false },
      ],
    },
  ],
};
function requestField(field: Partial<RequestType['fields'][number]>): RequestType['fields'][number] {
  return { dropped: false, required: false, requiredByConfiguration: false, labelTranslations: {}, helpTranslations: {}, ...field };
}
const INCIDENT: RequestType = {
  id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7e01',
  name: 'Report an incident',
  nameTranslations: { fr: 'Signaler un incident', en: 'Report an incident' },
  description: 'Something does not work.',
  descriptionTranslations: { en: 'Something does not work.' },
  icon: 'report',
  issueTypeId: BUG,
  issueType: { id: BUG, label: 'Bug', icon: 'bug_report', color: 'bug' },
  fields: [
    requestField({ builtin: 'summary', label: 'Summary', required: true, requiredByConfiguration: true }),
    requestField({ fieldId: APPLICATION, label: 'Application', required: true, requiredByConfiguration: true, kind: 'single_select' }),
    requestField({ fieldId: NOTES, label: 'Notes', kind: 'short_text', helpTranslations: { en: 'Anything else?' } }),
    requestField({ fieldId: GONE, label: 'Old field', dropped: true }),
  ],
  availability: 'available',
  position: 0,
  version: 2,
};
const QUESTION: RequestType = {
  ...INCIDENT,
  id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7e02',
  name: 'Ask a question',
  nameTranslations: { en: 'Ask a question' },
  description: null,
  descriptionTranslations: {},
  icon: 'help',
  issueTypeId: TASK,
  issueType: { id: TASK, label: 'Task', icon: 'task_alt', color: 'task' },
  fields: [requestField({ builtin: 'summary', label: 'Summary', required: true, requiredByConfiguration: true })],
  availability: 'required_field_not_offerable',
  position: 1,
  version: 1,
};
const TODO = '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7f01';
const DOING = '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7f02';
const STATUSES: { items: PortalStatusLabel[] } = {
  items: [
    { statusId: TODO, workflow: 'Standard workflow', status: 'To do', category: 'todo', configurationLabel: 'Received', labelTranslations: {}, label: 'Received' },
    {
      statusId: DOING,
      workflow: 'Standard workflow',
      status: 'Doing',
      category: 'in_progress',
      configurationLabel: null,
      labelTranslations: { en: 'Being handled' },
      label: 'Being handled',
    },
  ],
};

describe('request type rules', () => {
  const bug = OPTIONS.issueTypes[2];

  it('starts a new form with the summary, the required fields and the description', () => {
    const rows = rowsFor(bug);
    expect(rows.map((r) => [r.key, r.locked, r.required])).toEqual([
      ['builtin:summary', true, true],
      ['builtin:description', false, false],
      [`field:${APPLICATION}`, true, true],
    ]);
    expect(addable(bug, rows).map((o) => o.label)).toEqual(['Priority', 'Due date', 'Notes']);
    expect(addable(null, rows)).toEqual([]);
  });

  it('keeps the fields still offered, in their order, then adds the required ones', () => {
    const rows = rowsFor(bug, INCIDENT.fields);
    expect(rows.map((r) => r.key)).toEqual(['builtin:summary', `field:${APPLICATION}`, `field:${NOTES}`]);
    expect(rows[2].helpTranslations).toEqual({ en: 'Anything else?' });
    // Moved to tasks: Application and Notes are not offered there.
    expect(rowsFor(OPTIONS.issueTypes[1], rows).map((r) => r.key)).toEqual(['builtin:summary']);
    const back = rowsFor(bug, [{ builtin: 'due_date', required: true }]);
    expect(back.map((r) => [r.key, r.required])).toEqual([
      ['builtin:due_date', true],
      ['builtin:summary', true],
      [`field:${APPLICATION}`, true],
    ]);
  });

  it('sends each field as a built-in one or a configuration field, required when locked', () => {
    const rows = [...rowsFor(bug), newRow(bug.fields[5])];
    rows[2] = { ...rows[2], required: false };
    expect(fieldsBody(rows)).toEqual([
      { builtin: 'summary', required: true, labelTranslations: {}, helpTranslations: {} },
      { builtin: 'description', required: false, labelTranslations: {}, helpTranslations: {} },
      { fieldId: APPLICATION, required: true, labelTranslations: {}, helpTranslations: {} },
      { fieldId: NOTES, required: false, labelTranslations: {}, helpTranslations: {} },
    ]);
    expect(refKey({ builtin: 'priority' })).toBe('builtin:priority');
    expect(refKey({ fieldId: NOTES })).toBe(`field:${NOTES}`);
  });

  it('reorders ids and counts the fields shown', () => {
    expect(reorderedIds([{ id: 'a' }, { id: 'b' }, { id: 'c' }], 0, 2)).toEqual(['b', 'c', 'a']);
    expect(shownCount(INCIDENT.fields)).toBe(3);
  });
});

describe('PortalRequestTypesTab', () => {
  const base = `/api/v1/portals/${SUPPORT.id}`;
  const isList = (url: string, method: string) => url === `${base}/request-types` && method === 'GET';
  const isOptions = (url: string) => url === `${base}/request-type-options`;
  const isStatuses = (url: string, method: string) => url === `${base}/status-labels` && method === 'GET';
  const isRequestType = (id: string, method: string) => (url: string, m: string) => url === `${base}/request-types/${id}` && m === method;

  async function open(items: RequestType[] = [INCIDENT, QUESTION]) {
    const kit = setup([
      {
        path: 'portals/:id',
        component: PortalSettingsPage,
        children: [{ path: 'request-types', component: PortalRequestTypesTab }],
      },
    ]);
    const harness = await RouterTestingHarness.create();
    await harness.navigateByUrl(`/portals/${SUPPORT.id}/request-types`);
    await kit.reply(isPortal(SUPPORT.id), { ...SUPPORT, requestTypeCount: items.length });
    await kit.reply(isList, { items });
    await kit.reply(isOptions, OPTIONS);
    await kit.reply(isStatuses, items.length ? STATUSES : { items: [] });
    const tab = () => kit.root().querySelector('app-portal-request-types-tab')!;
    const labels = () => tab().querySelector('section[aria-labelledby="status-labels-title"]')!;
    const rows = () => Array.from(tab().querySelectorAll('tr[mat-row]'));
    const select = async (selector: string, option: string) => {
      await kit.click(kit.dialog().querySelector(`${selector} .mat-mdc-select-trigger`));
      await kit.click(Array.from(document.querySelectorAll('mat-option')).find((o) => kit.text(o)?.endsWith(option)) ?? null);
    };
    const fieldKeys = () => Array.from(kit.dialog().querySelectorAll('li.field')).map((f) => f.getAttribute('data-key'));
    const field = (key: string) => kit.dialog().querySelector(`li.field[data-key="${key}"]`)!;
    return { ...kit, harness, tab, labels, rows, select, fieldKeys, field };
  }

  afterEach(() => {
    TestBed.inject(MatDialog).closeAll();
    TestBed.inject(HttpTestingController).verify();
  });

  it('lists the request types in their order and moves them with the arrow buttons', async () => {
    const { rows, text, click, reply, tab, harness } = await open();
    expect(rows().map((r) => Array.from(r.querySelectorAll('td')).slice(2, 4).map((c) => text(c)))).toEqual([
      ['Bug', '3 field(s)'],
      ['Task', '1 field(s)'],
    ]);
    expect(rows().map((r) => [text(r.querySelector('.type-icon')), text(r.querySelector('.name')), text(r.querySelector('.secondary'))])).toEqual([
      ['report', 'Report an incident', 'Something does not work.'],
      ['help', 'Ask a question', undefined],
    ]);
    expect(text(rows()[1].querySelector('.warning'))).toBe('Hidden from requesters: the configuration requires a field a portal cannot offer.');
    expect(rows()[0].querySelector('.warning')).toBeNull();
    expect(rows()[0].querySelector<HTMLButtonElement>('button.up')!.disabled).toBe(true);
    expect(rows()[1].querySelector<HTMLButtonElement>('button.down')!.disabled).toBe(true);
    expect(await axeViolations(harness.routeNativeElement!.parentElement!)).toEqual([]);

    await click(rows()[0].querySelector('button.down'));
    const moved = await reply((url, method) => url === `${base}/request-types/order` && method === 'PUT', {
      items: [{ ...QUESTION, position: 0 }, { ...INCIDENT, position: 1 }],
    });
    expect(moved.request.body).toEqual({ ids: [QUESTION.id, INCIDENT.id] });
    expect(text(tab().querySelector('[role="status"]'))).toBe('Report an incident is now in position 2.');
    expect(rows().map((r) => text(r.querySelector('.name')))).toEqual(['Ask a question', 'Report an incident']);
  });

  it('says when there is no request type yet, nor statuses', async () => {
    const { tab, text, labels } = await open([]);
    expect(text(tab().querySelector('ui-empty-state'))).toContain('No request type yet');
    expect(Array.from(labels().querySelectorAll('.intro')).map((p) => text(p))).toContain(
      'The statuses appear here once the portal has a request type.',
    );
    expect(labels().querySelector('button.save-labels')).toBeNull();
  });

  it('adds a request type: the fields offered follow the ticket type, required ones locked', async () => {
    const { tab, button, click, dialog, select, fieldKeys, field, type, reply, closed, text, http } = await open();
    await click(button('Add', tab()));
    expect(text(dialog().querySelector('h2'))).toBe('New request type');
    // The first type a form can use: tasks (epics require a field a portal cannot offer).
    expect(fieldKeys()).toEqual(['builtin:summary', 'builtin:description']);
    await select('mat-select[formcontrolname="issueTypeId"]', 'Bug');
    expect(fieldKeys()).toEqual(['builtin:summary', 'builtin:description', `field:${APPLICATION}`]);
    const application = field(`field:${APPLICATION}`);
    expect(text(application.querySelector('.secondary'))).toBe('Required by the configuration');
    expect(application.querySelector<HTMLButtonElement>('button[role="switch"]')!.disabled).toBe(true);
    expect(application.querySelector<HTMLButtonElement>('button.remove')!.disabled).toBe(true);
    expect(text(field('builtin:summary').querySelector('.secondary'))).toBe('Always required');
    expect(field('builtin:summary').querySelector<HTMLButtonElement>('button.remove')!.disabled).toBe(true);

    await click(field('builtin:description').querySelector('button.remove'));
    await select('.add-field', 'Notes');
    expect(fieldKeys()).toEqual(['builtin:summary', `field:${APPLICATION}`, `field:${NOTES}`]);
    await click(field(`field:${NOTES}`).querySelector('button[role="switch"]'));
    await click(field(`field:${NOTES}`).querySelector('button.up'));
    const customize = field(`field:${NOTES}`).querySelector('button.customize')!;
    await click(customize);
    expect(customize.getAttribute('aria-expanded')).toBe('true');
    await type(field(`field:${NOTES}`).querySelector('.customization input[lang="en"]'), 'Details');

    // The name is required in French, the fallback language.
    await click(dialog().querySelector('button[type="submit"]'));
    expect(http.match((r) => r.method === 'POST')).toEqual([]);
    const name = dialog().querySelector('ui-translatable-input')!;
    await type(name.querySelector('input[lang="fr"]'), 'Signaler un incident');
    await type(name.querySelector('input[lang="en"]'), 'Report an incident');
    await click(dialog().querySelector('button[type="submit"]'));
    const created = await reply((url, method) => url === `${base}/request-types` && method === 'POST', INCIDENT, 201);
    expect(created.request.headers.get('Idempotency-Key')).toBeTruthy();
    expect(created.request.body).toEqual({
      nameTranslations: { fr: 'Signaler un incident', en: 'Report an incident' },
      descriptionTranslations: {},
      icon: 'report',
      issueTypeId: BUG,
      fields: [
        { builtin: 'summary', required: true, labelTranslations: {}, helpTranslations: {} },
        { fieldId: NOTES, required: true, labelTranslations: { en: 'Details' }, helpTranslations: {} },
        { fieldId: APPLICATION, required: true, labelTranslations: {}, helpTranslations: {} },
      ],
    });
    await closed();
    await reply(isList, { items: [INCIDENT, QUESTION] });
    await reply(isStatuses, STATUSES);
    await reply(isPortal(SUPPORT.id), { ...SUPPORT, requestTypeCount: 2 });
    expect(text(tab().querySelector('[role="status"]'))).toBe('Report an incident is saved.');
  });

  it('edits a request type with its version, leaving out the fields no longer offered', async () => {
    const { rows, click, dialog, fieldKeys, reply, text, type } = await open();
    await click(rows()[0].querySelector('button.edit'));
    expect(text(dialog().querySelector('h2'))).toBe('Edit the request type');
    expect(text(dialog().querySelector('[role="status"]'))).toBe(
      '1 field(s) no longer offered by the project configuration will be removed when you save.',
    );
    expect(fieldKeys()).toEqual(['builtin:summary', `field:${APPLICATION}`, `field:${NOTES}`]);

    await click(dialog().querySelector('button[type="submit"]'));
    const refused = await reply(
      isRequestType(INCIDENT.id, 'PUT'),
      problem(400, 'validation_failed', [{ field: 'nameTranslations.en', code: 'too_long' }]),
      400,
    );
    expect(refused.request.headers.get('If-Match')).toBe('"2"');
    expect((refused.request.body as { fields: object[] }).fields).toEqual([
      { builtin: 'summary', required: true, labelTranslations: {}, helpTranslations: {} },
      { fieldId: APPLICATION, required: true, labelTranslations: {}, helpTranslations: {} },
      { fieldId: NOTES, required: false, labelTranslations: {}, helpTranslations: { en: 'Anything else?' } },
    ]);
    expect(text(dialog().querySelector('mat-error'))).toBe('The text is too long.');

    // Corrected, the name is sent again.
    await type(dialog().querySelector('ui-translatable-input input[lang="en"]'), 'Incident');
    await click(dialog().querySelector('button[type="submit"]'));
    await reply(isRequestType(INCIDENT.id, 'PUT'), problem(412, 'precondition_failed'), 412);
    expect(text(dialog().querySelector('[role="alert"]'))).toContain('changed this item in the meantime');
  });

  it('removes a request type after confirmation', async () => {
    const { rows, click, dialog, button, reply, closed, text, tab } = await open();
    await click(rows()[1].querySelector('button.edit'));
    await click(button('Remove', dialog()));
    expect(text(dialog().querySelector('h2'))).toBe('Remove Ask a question?');
    await click(button('Remove', dialog()));
    await closed();
    const removed = await reply(isRequestType(QUESTION.id, 'DELETE'), null, 204);
    expect(removed.request.headers.get('If-Match')).toBe('"1"');
    await closed();
    await reply(isList, { items: [INCIDENT] });
    await reply(isStatuses, STATUSES);
    await reply(isPortal(SUPPORT.id), { ...SUPPORT, requestTypeCount: 1 });
    expect(text(tab().querySelector('[role="status"]'))).toBe('Ask a question is removed.');
    expect(rows().length).toBe(1);
  });

  it('sets the labels requesters see for the statuses', async () => {
    const { labels, text, type, click, reply } = await open();
    const statuses = () => Array.from(labels().querySelectorAll('li.status'));
    expect(statuses().map((s) => text(s.querySelector('.shown')))).toEqual(['Requesters see: Received', 'Requesters see: Being handled']);
    expect(text(statuses()[1].querySelector('.secondary'))).toBe('Standard workflow · In progress');
    await type(statuses()[0].querySelector('input[lang="fr"]'), 'Reçue par l’équipe');
    await click(labels().querySelector('button.save-labels'));
    const saved = await reply((url, method) => url === `${base}/status-labels` && method === 'PUT', {
      items: [{ ...STATUSES.items[0], labelTranslations: { fr: 'Reçue par l’équipe' } }, STATUSES.items[1]],
    });
    expect(saved.request.body).toEqual({
      labels: [
        { statusId: TODO, labelTranslations: { fr: 'Reçue par l’équipe' } },
        { statusId: DOING, labelTranslations: { en: 'Being handled' } },
      ],
    });
    expect(text(labels().querySelector('[role="status"]'))).toBe('The status labels are saved.');
  });
});

const PENDING: PortalInvitation = {
  id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7e01',
  email: 'ana@client.example',
  status: 'pending',
  expiresAt: '2026-12-14T09:00:00Z',
  invitedBy: 'Alice Admin',
  acceptedBy: null,
  acceptedAt: null,
  createdAt: '2026-12-07T09:00:00Z',
  version: 1,
};
const ACCEPTED: PortalInvitation = {
  ...PENDING,
  id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7e02',
  email: 'bob@client.example',
  status: 'accepted',
  acceptedBy: 'Bob Client',
  acceptedAt: '2026-12-08T09:00:00Z',
  invitedBy: null,
  version: 2,
};
const REVOKED: PortalInvitation = { ...PENDING, id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7e03', email: 'eve@client.example', status: 'revoked' };

describe('invitation rules', () => {
  it('offers to send again what is not accepted nor revoked, and to revoke what is not revoked yet', () => {
    expect(invitationActions(PENDING)).toEqual({ resend: true, revoke: true });
    expect(invitationActions({ ...PENDING, status: 'expired' })).toEqual({ resend: true, revoke: true });
    expect(invitationActions(ACCEPTED)).toEqual({ resend: false, revoke: true });
    expect(invitationActions(REVOKED)).toEqual({ resend: false, revoke: false });
  });
});

describe('PortalInvitationsTab', () => {
  const base = `/api/v1/portals/${SUPPORT.id}/invitations`;
  const isList = (url: string, method: string) => url.startsWith(`${base}?`) && method === 'GET';

  async function open(portal: Portal = SUPPORT, page: { items: PortalInvitation[]; nextCursor: string | null } = { items: [PENDING, ACCEPTED, REVOKED], nextCursor: null }) {
    const kit = setup([
      {
        path: 'portals/:id',
        component: PortalSettingsPage,
        children: [{ path: 'invitations', component: PortalInvitationsTab }],
      },
    ]);
    const harness = await RouterTestingHarness.create();
    await harness.navigateByUrl(`/portals/${SUPPORT.id}/invitations`);
    await kit.reply(isPortal(SUPPORT.id), portal);
    const listed = await kit.reply(isList, page);
    const tab = () => kit.root().querySelector('app-portal-invitations-tab')!;
    const rows = () => Array.from(tab().querySelectorAll('tr[mat-row]'));
    const menuItems = async (row: Element) => {
      await kit.click(row.querySelector('button[aria-label^="Actions"]'));
      const panel = Array.from(document.querySelectorAll('.mat-mdc-menu-panel')).at(-1);
      return Array.from(panel?.querySelectorAll('[mat-menu-item]') ?? []);
    };
    return { ...kit, harness, tab, rows, menuItems, listed };
  }

  afterEach(() => {
    TestBed.inject(MatDialog).closeAll();
    TestBed.inject(HttpTestingController).verify();
  });

  it('lists the invitations with their status, and only the actions each allows', async () => {
    const { rows, text, tab, listed, menuItems, harness } = await open();
    expect(listed.request.urlWithParams).toBe(`${base}?limit=50`);
    expect(text(tab().querySelector('.intro'))).toContain('Invite customers and suppliers by email.');
    expect(
      rows().map((r) => [text(r.querySelector('.name')), text(r.querySelector('.secondary')), ...Array.from(r.querySelectorAll('td')).slice(1, 3).map((c) => text(c))]),
    ).toEqual([
      ['ana@client.example', 'Sent on Dec 7, 2026', 'Status: Pending', 'Alice Admin'],
      ['bob@client.example', 'Accepted by Bob Client on Dec 8, 2026', 'Status: Accepted', '–'],
      ['eve@client.example', 'Sent on Dec 7, 2026', 'Status: Revoked', 'Alice Admin'],
    ]);
    expect(rows()[2].querySelector('button[aria-label^="Actions"]')).toBeNull();
    expect(await axeViolations(harness.routeNativeElement!.parentElement!)).toEqual([]);
    expect((await menuItems(rows()[1])).map((i) => text(i))).toEqual(['cancel Revoke']);
  });

  it('invites an email, and keeps a refusal in the dialog', async () => {
    const { tab, click, type, dialog, reply, text, closed, button } = await open(SUPPORT, { items: [], nextCursor: null });
    expect(text(tab().querySelector('ui-empty-state'))).toContain('No invitation yet');
    await click(button('person_add Invite'));
    await click(dialog().querySelector('button[type="submit"]'));
    expect(text(dialog().querySelector('mat-error'))).toBe('This field is required.');

    await type(dialog().querySelector('input[type="email"]'), ' ana@client.example ');
    await click(dialog().querySelector('button[type="submit"]'));
    const refused = await reply((url, method) => url === base && method === 'POST', problem(409, 'portal_invitation.pending'), 409);
    expect(refused.request.body).toEqual({ email: 'ana@client.example' });
    expect(text(dialog().querySelector('[role="alert"]'))).toBe('This email already has a pending invitation: send it again instead.');

    await click(dialog().querySelector('button[type="submit"]'));
    await reply((url, method) => url === base && method === 'POST', PENDING, 201);
    await closed();
    await reply(isList, { items: [PENDING], nextCursor: null });
    expect(text(tab().querySelector('[role="status"]'))).toBe('Invitation sent to ana@client.example.');
  });

  it('sends an invitation again and revokes one after confirmation', async () => {
    const { rows, click, reply, text, tab, menuItems, dialog, button, closed } = await open();
    await click((await menuItems(rows()[0])).find((i) => text(i) === 'send Send again') ?? null);
    await reply((url, method) => url === `${base}/${PENDING.id}/resend` && method === 'POST', { ...PENDING, version: 2 });
    await reply(isList, { items: [PENDING, ACCEPTED], nextCursor: null });
    expect(text(tab().querySelector('[role="status"]'))).toBe('Invitation sent again to ana@client.example.');

    await click((await menuItems(rows()[1])).find((i) => text(i) === 'cancel Revoke') ?? null);
    expect(text(dialog().querySelector('h2'))).toBe('Revoke the invitation of bob@client.example?');
    await click(button('Revoke', dialog()));
    await closed();
    const revoked = await reply((url, method) => url === `${base}/${ACCEPTED.id}` && method === 'DELETE', null, 204);
    expect(revoked.request.headers.get('If-Match')).toBe('"2"');
    await reply(isList, { items: [PENDING], nextCursor: null });
    expect(text(tab().querySelector('[role="status"]'))).toBe('Invitation of bob@client.example revoked.');
  });

  it('searches and shows more pages', async () => {
    const { tab, type, reply, rows, click, button, settle } = await open(SUPPORT, { items: [PENDING], nextCursor: 'next' });
    await click(button('Show more'));
    const more = await reply(isList, { items: [ACCEPTED], nextCursor: null });
    expect(more.request.urlWithParams).toBe(`${base}?limit=50&cursor=next`);
    expect(rows().length).toBe(2);
    expect(button('Show more')).toBeNull();

    await type(tab().querySelector('input[type="search"]'), 'bob');
    await new Promise((resolve) => setTimeout(resolve, 350));
    await settle();
    const searched = await reply(isList, { items: [ACCEPTED], nextCursor: null });
    expect(searched.request.urlWithParams).toBe(`${base}?search=bob&limit=50`);
    expect(rows().length).toBe(1);
  });

  it('explains that an internal portal takes no invitations', async () => {
    const { tab, text, button } = await open({ ...SUPPORT, visibility: 'internal' }, { items: [], nextCursor: null });
    expect(text(tab().querySelector('.intro'))).toContain('An internal portal takes no invitations');
    expect(button('person_add Invite')).toBeNull();
  });
});
