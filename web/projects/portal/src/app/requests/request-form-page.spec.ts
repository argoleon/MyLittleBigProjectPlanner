/**
 * Tests of the request form (L13-US03), the API mocked at the HTTP level
 * and the real translations: fields rendered from the request type in its
 * order, with their labels, help and required marks; checks before
 * sending; the request sent once with what was filled in, files attached
 * to it, the requester led to it; API errors placed on their fields; a
 * visitor without an account asked to sign in, or sending the request with
 * an email and a solved captcha where the portal allows it (L13-US05); a
 * request type no longer offered; accessibility.
 */
import { HttpTestingController } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { By } from '@angular/platform-browser';
import { PortalRequestType } from 'ui';
import { axeViolations } from 'ui/testing';

import { SIGNED_OUT, SITE, openPortal, problem } from '../testing/portal-harness';
import { RequestFormPage, formFieldOf } from './request-form-page';

const INCIDENT: PortalRequestType = {
  id: 'rt-1',
  name: 'Report an incident',
  description: 'A service or a device does not work.',
  icon: 'report',
  fields: [
    { builtin: 'summary', required: true, help: 'In a few words.' },
    { builtin: 'priority', label: 'Impact', required: true },
    {
      field: {
        fieldId: 'f-app',
        key: 'application',
        calculated: false,
        kind: 'single_select',
        mode: 'visible',
        label: 'Application',
        values: [
          { id: 'v-mail', label: 'Mail', children: [] },
          { id: 'v-vpn', label: 'VPN', children: [] },
        ],
      },
      label: 'Application concerned',
      required: true,
    },
    { field: { calculated: false, fieldId: 'f-room', key: 'room', kind: 'short_text', mode: 'required', label: 'Room' }, help: 'Building and floor.', required: false },
    { field: { calculated: false, fieldId: 'f-blocked', key: 'blocked', kind: 'checkbox', mode: 'visible', label: 'I am blocked' }, required: false },
    { builtin: 'description', required: false },
  ],
};

const CREATED = {
  key: 'SUP-7',
  summary: 'Mail is down',
  descriptionHtml: null,
  status: { label: 'Received', category: 'todo' },
  createdAt: '2026-12-08T09:00:00Z',
  updatedAt: '2026-12-08T09:00:00Z',
  comments: [],
  attachments: [],
};

/** The portal taking requests without an account, for a visitor without one. */
const ANONYMOUS = { ...SIGNED_OUT, anonymousEnabled: true };

/** Solved by the nonce 5 (`proof-of-work.spec.ts`). */
const CHALLENGE = {
  id: 'ch-1',
  salt: 'salt',
  difficulty: 8,
  algorithm: 'SHA-256',
  expiresAt: '2026-12-08T09:10:00Z',
};

/** The form of `INCIDENT`, the portal and its request types answered. */
async function openForm(site: object = SITE, requestTypes: object = { items: [INCIDENT] }) {
  const portal = await openPortal('/it-support/new/rt-1');
  await portal.respond('GET', '/api/v1/portal/it-support', site);
  await portal.respond('GET', '/api/v1/portal/it-support/request-types', requestTypes);
  const main = () => portal.element.querySelector('main')!;
  const page = () => portal.fixture.debugElement.query(By.directive(RequestFormPage)).componentInstance as RequestFormPage;
  const click = async (element: Element | null | undefined) => {
    (element as HTMLElement).click();
    await portal.settle();
  };
  const type = async (input: Element | null, value: string) => {
    (input as HTMLInputElement).value = value;
    input!.dispatchEvent(new Event('input'));
    input!.dispatchEvent(new Event('blur'));
    await portal.settle();
  };
  const choose = async (select: Element | null, label: string) => {
    await click(select?.querySelector('.mat-mdc-select-trigger'));
    // The last match: a panel closing may linger before the one just opened.
    await click(Array.from(document.querySelectorAll('mat-option')).reverse().find((o) => o.textContent?.trim() === label));
  };
  const labels = () => Array.from(main().querySelectorAll('form mat-label, form mat-checkbox label, form ui-rich-text-editor .label')).map((l) => l.textContent?.replace(/\s+/g, ' ').trim());
  const errors = () => Array.from(main().querySelectorAll('mat-error')).map((e) => e.textContent?.trim()).filter(Boolean);
  const submit = () => click(main().querySelector('button[type="submit"]'));
  return { ...portal, main, page, click, type, choose, labels, errors, submit };
}

describe('RequestFormPage', () => {
  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('renders the fields of the request type in its order, with their labels, help and required marks', async () => {
    const { main, labels, text, element } = await openForm();
    expect(text('main h1')).toBe('report Report an incident');
    expect(text('main .intro')).toBe('A service or a device does not work.');
    expect(labels()).toEqual(['Summary', 'Impact', 'Application concerned', 'Room', 'I am blocked', 'Description']);
    const required = Array.from(main().querySelectorAll('form input:not([type="file"]):not([type="checkbox"]), form mat-select')).map((c) => c.getAttribute('aria-required'));
    expect(required).toEqual(['true', 'true', 'true', 'false']);
    const hints = Array.from(main().querySelectorAll('mat-hint')).map((h) => h.textContent?.trim());
    expect(hints).toEqual(['In a few words.', 'Building and floor.']);
    expect(document.title).toBe('New request · Request portal');
    expect(await axeViolations(element)).toEqual([]);
  });

  it('checks the required fields before sending anything', async () => {
    const { submit, errors, http, element } = await openForm();
    await submit();
    http.expectNone((r) => r.method === 'POST');
    expect(errors()).toEqual(['This field is required.', 'This field is required.', 'This field is required.']);
    expect(await axeViolations(element)).toEqual([]);
  });

  it('sends the request with what was filled in, attaches the files to it, and leads to it', async () => {
    const { main, type, choose, click, submit, page, respond, router, settle } = await openForm();
    await type(main().querySelector('input[maxlength="255"]'), '  Mail is down ');
    await choose(main().querySelector('mat-form-field:nth-of-type(2) mat-select'), 'High');
    await choose(main().querySelector('mat-select[aria-label="Application concerned"]'), 'Mail');
    await click(main().querySelector('mat-checkbox input'));
    page()['form'].controls.description.setValue({ type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'Since 9am.' }] }] });
    // Two files picked, one removed.
    const picker = main().querySelector<HTMLInputElement>('input[type="file"]')!;
    const file = new File(['png'], 'screen.png', { type: 'image/png' });
    Object.defineProperty(picker, 'files', { value: [file, new File(['x'], 'other.txt')], configurable: true });
    picker.dispatchEvent(new Event('change'));
    await settle();
    await click(main().querySelectorAll('.file button')[1]);
    expect(Array.from(main().querySelectorAll('.file-name')).map((n) => n.textContent)).toEqual(['screen.png']);

    await submit();
    const sent = await respond('POST', '/api/v1/portal/it-support/requests', CREATED, 201);
    expect(sent.request.headers.get('Idempotency-Key')).toMatch(/^[0-9a-f-]{36}$/);
    expect(sent.request.headers.get('Accept-Language')).toBe('en');
    expect(sent.request.body).toEqual({
      requestTypeId: 'rt-1',
      summary: 'Mail is down',
      description: { type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'Since 9am.' }] }] },
      priority: 'high',
      fields: { 'f-app': 'v-mail', 'f-blocked': true },
    });
    expect(main().querySelector('.attachments .help')?.textContent).toContain('The team that handles your request sees the files you add.');
    const attachment = { id: 'a1', name: 'screen.png', size: 3, mediaType: 'image/png', status: 'pending', mine: true, createdAt: CREATED.createdAt };
    const announced = await respond('POST', '/api/v1/portal/it-support/requests/SUP-7/attachments', { attachment, uploadUrl: '/upload/a1' }, 201);
    expect(announced.request.body).toEqual({ name: 'screen.png', size: 3, mediaType: 'image/png' });
    await respond('PUT', '/upload/a1', '');
    await respond('POST', '/api/v1/portal/it-support/requests/SUP-7/attachments/a1/uploaded', { ...attachment, status: 'scanning' });
    await respond('GET', '/api/v1/portal/it-support/requests/SUP-7', CREATED);
    expect(router.url).toBe('/it-support/requests/SUP-7');
  });

  it('places the errors of the API on their fields', async () => {
    const { main, type, choose, submit, respond, errors, text } = await openForm();
    await type(main().querySelector('input[maxlength="255"]'), 'Mail is down');
    await choose(main().querySelector('mat-form-field:nth-of-type(2) mat-select'), 'High');
    await choose(main().querySelector('mat-select[aria-label="Application concerned"]'), 'VPN');
    await submit();
    await respond(
      'POST',
      '/api/v1/portal/it-support/requests',
      problem(400, 'validation_failed', [{ field: 'fields.f-app', code: 'not_allowed' }]),
      400,
    );
    expect(text('main form > [role="alert"]')).toBeUndefined();
    expect(errors()).toEqual(['Not allowed here.']);
    expect(main().querySelector('ui-field-input mat-error')?.textContent?.trim()).toBe('Not allowed here.');

    // The field changed, sent again: a refusal no field holds is said above the form.
    await choose(main().querySelector('mat-select[aria-label="Application concerned"]'), 'Mail');
    expect(errors()).toEqual([]);
    await submit();
    await respond('POST', '/api/v1/portal/it-support/requests', problem(409, 'node.archived'), 409);
    expect(text('main form > [role="alert"]')).toBe('This project is archived: it is read-only until it is restored.');
  });

  it('asks a visitor without an account to sign in, coming back to the form', async () => {
    const { main, element } = await openForm(SIGNED_OUT);
    expect(main().querySelector('form')).toBeNull();
    expect(main().querySelector('ui-empty-state a')?.getAttribute('href')).toBe('/it-support/sign-in?returnUrl=%2Fit-support%2Fnew%2Frt-1');
    expect(await axeViolations(element)).toEqual([]);
  });

  it('takes a request without an account: an email, a solved captcha, an empty honeypot, no files', async () => {
    const { main, type, choose, submit, respond, http, labels, errors, text, element } =
      await openForm(ANONYMOUS);
    expect(labels()[0]).toBe('Your email address');
    expect(main().querySelector('.attachments')).toBeNull();
    expect(main().querySelector('.trap')?.getAttribute('aria-hidden')).toBe('true');
    expect(main().querySelector('.trap input')?.getAttribute('tabindex')).toBe('-1');
    expect(main().querySelector('form .help a')?.getAttribute('href')).toBe(
      '/it-support/sign-in?returnUrl=%2Fit-support%2Fnew%2Frt-1',
    );
    expect(await axeViolations(element)).toEqual([]);

    // Checked before anything is asked for, the email included.
    await submit();
    http.expectNone((r) => r.url.endsWith('/captcha'));
    expect(errors()).toHaveLength(4);
    await type(main().querySelector('input[type="email"]'), 'nope');
    expect(errors()[0]).toBe('Enter a valid email address.');

    await type(main().querySelector('input[type="email"]'), ' m.roche@client.example ');
    await type(main().querySelector('input[maxlength="255"]'), 'Mail is down');
    await choose(main().querySelector('mat-form-field:nth-of-type(3) mat-select'), 'High');
    await choose(main().querySelector('mat-select[aria-label="Application concerned"]'), 'Mail');
    await submit();
    await respond('GET', '/api/v1/portal/it-support/captcha', CHALLENGE);
    const sent = await respond(
      'POST',
      '/api/v1/portal/it-support/anonymous-requests',
      { key: 'SUP-7', email: 'm.roche@client.example' },
      201,
    );
    expect(sent.request.headers.get('Accept-Language')).toBe('en');
    expect(sent.request.body).toEqual({
      email: 'm.roche@client.example',
      captcha: { id: 'ch-1', nonce: '5' },
      request: {
        requestTypeId: 'rt-1',
        summary: 'Mail is down',
        priority: 'high',
        fields: { 'f-app': 'v-mail', 'f-blocked': false },
      },
    });
    expect(main().querySelector('form')).toBeNull();
    expect(text('main ui-empty-state [aria-level="2"]')).toBe('Request SUP-7 received');
    expect(text('main ui-empty-state')).toContain(
      'A link to follow it was sent to m.roche@client.example.',
    );
    expect(await axeViolations(element)).toEqual([]);
  });

  it('places the errors of a request without an account, with a new challenge for each try', async () => {
    const { main, type, choose, submit, respond, errors, text } = await openForm(ANONYMOUS);
    await type(main().querySelector('input[type="email"]'), 'm.roche@client.example');
    await type(main().querySelector('input[maxlength="255"]'), 'Mail is down');
    await choose(main().querySelector('mat-form-field:nth-of-type(3) mat-select'), 'High');
    await choose(main().querySelector('mat-select[aria-label="Application concerned"]'), 'VPN');
    await submit();
    await respond('GET', '/api/v1/portal/it-support/captcha', CHALLENGE);
    await respond(
      'POST',
      '/api/v1/portal/it-support/anonymous-requests',
      problem(400, 'validation_failed', [
        { field: 'request.fields.f-app', code: 'not_allowed' },
        { field: 'email', code: 'email' },
      ]),
      400,
    );
    expect(errors()).toEqual(['Enter a valid email address.', 'Not allowed here.']);

    await type(main().querySelector('input[type="email"]'), 'marie@client.example');
    await choose(main().querySelector('mat-select[aria-label="Application concerned"]'), 'Mail');
    await submit();
    await respond('GET', '/api/v1/portal/it-support/captcha', { ...CHALLENGE, id: 'ch-2' });
    const sent = await respond(
      'POST',
      '/api/v1/portal/it-support/anonymous-requests',
      problem(400, 'captcha.invalid'),
      400,
    );
    expect((sent.request.body as { captcha: object }).captcha).toEqual({ id: 'ch-2', nonce: '5' });
    expect(text('main form > [role="alert"]')).toBe(
      'The robot check failed or expired. Send the request again.',
    );
    expect(main().querySelector<HTMLButtonElement>('button[type="submit"]')?.disabled).toBe(false);
  });

  it('says when too many requests were sent without an account', async () => {
    const { main, type, choose, submit, respond, text } = await openForm(ANONYMOUS);
    await type(main().querySelector('input[type="email"]'), 'm.roche@client.example');
    await type(main().querySelector('input[maxlength="255"]'), 'Mail is down');
    await choose(main().querySelector('mat-form-field:nth-of-type(3) mat-select'), 'High');
    await choose(main().querySelector('mat-select[aria-label="Application concerned"]'), 'Mail');
    await submit();
    await respond('GET', '/api/v1/portal/it-support/captcha', CHALLENGE);
    await respond(
      'POST',
      '/api/v1/portal/it-support/anonymous-requests',
      problem(429, 'too_many_requests'),
      429,
    );
    expect(text('main form > [role="alert"]')).toBe(
      'Too many attempts. Try again in a few minutes.',
    );
  });

  it('says when the request type is no longer offered', async () => {
    const { text, main } = await openForm(SITE, { items: [] });
    expect(text('main [aria-level="1"]')).toBe('Request type not available');
    expect(main().querySelector('form')).toBeNull();
  });
});

describe('formFieldOf', () => {
  it('lets the request type name the field and require it', () => {
    const field = { calculated: false, fieldId: 'f', key: 'k', kind: 'short_text' as const, mode: 'required' as const, label: 'Room' };
    expect(formFieldOf({ field, required: false })).toEqual({ ...field, mode: 'visible' });
    expect(formFieldOf({ field: { ...field, mode: 'visible' }, label: 'Office', required: true })).toEqual({ ...field, label: 'Office', mode: 'required' });
    expect(formFieldOf({ builtin: 'summary', required: true })).toBeNull();
  });
});
