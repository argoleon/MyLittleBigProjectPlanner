/**
 * Tests of the Emails tab of a portal's settings (L13-US06), the API mocked
 * at the HTTP level and the real translations: the rules carrying a body
 * from plain to rich text and back; one panel per email, default or
 * customized; editing and saving a template, switching its format,
 * previewing it with the API's errors on their fields, resetting it after
 * confirmation; accessibility.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { MatDialog } from '@angular/material/dialog';
import { provideRouter, withComponentInputBinding } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { Portal, PortalEmailTemplate, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { bodyOf, docToText, draftOf, textToDoc } from './portal-emails';
import { PortalEmailsTab } from './portal-emails-tab';
import { PortalSettingsPage } from './portal-settings-page';

const SUPPORT: Portal = {
  id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7d01',
  name: 'IT support',
  slug: 'it-support',
  path: '/portal/it-support',
  project: { id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7a01', key: 'SUP', name: 'Support', archived: false },
  visibility: 'public',
  anonymousEnabled: true,
  selfSignupEnabled: false,
  published: true,
  publishedAt: '2026-12-07T10:00:00Z',
  createdAt: '2026-12-07T09:00:00Z',
  requestTypeCount: 1,
  version: 3,
  brandColor: null,
  welcomeTranslations: {},
  logo: null,
  rateLimitPerMinute: null,
  defaultRateLimitPerMinute: 300,
  tenantRateLimitPerMinute: 1000,
};
const BASE = `/api/v1/portals/${SUPPORT.id}/email-templates`;
const VARIABLES = ['portal', 'key', 'summary', 'status'];

const RECEIVED: PortalEmailTemplate = {
  notice: 'received',
  customized: false,
  format: 'text',
  subjectTranslations: { fr: 'Demande {{key}} reçue', en: 'Request {{key}} received' },
  bodyTranslations: { fr: 'Bonjour,\n\nNous avons reçu {{key}}.', en: 'Hello,\n\nWe received {{key}}.' },
  variables: VARIABLES,
  updatedAt: null,
};
const STATUS: PortalEmailTemplate = {
  ...RECEIVED,
  notice: 'status_changed',
  subjectTranslations: { fr: 'Demande {{key}} : {{status}}', en: 'Request {{key}}: {{status}}' },
  bodyTranslations: { fr: 'Statut : {{status}}', en: 'Status: {{status}}' },
};
const RICH_DOC = { type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: '{{comment}}', marks: [{ type: 'bold' }] }] }] };
const COMMENTED: PortalEmailTemplate = {
  notice: 'commented',
  customized: true,
  format: 'rich',
  subjectTranslations: { fr: 'Réponse sur {{key}}', en: 'Reply on {{key}}' },
  bodyTranslations: { fr: RICH_DOC, en: RICH_DOC },
  variables: [...VARIABLES, 'comment'],
  updatedAt: '2026-12-09T08:00:00Z',
};
const TEMPLATES = { items: [RECEIVED, STATUS, COMMENTED] };

function problem(status: number, code: string, errors: object[] = []) {
  return { type: `urn:mlbpp:problem:${code}`, title: code, status, code, errors };
}

describe('portal email rules', () => {
  it('carries a plain text body to rich text: paragraphs at blank lines, line breaks kept', () => {
    expect(textToDoc('Hello,\n\nLine one\nLine two\n\n\n')).toEqual({
      type: 'doc',
      content: [
        { type: 'paragraph', content: [{ type: 'text', text: 'Hello,' }] },
        { type: 'paragraph', content: [{ type: 'text', text: 'Line one' }, { type: 'hardBreak' }, { type: 'text', text: 'Line two' }] },
      ],
    });
    expect(textToDoc('  \n\n ')).toBeNull();
  });

  it('carries a rich text body back to plain text, block by block', () => {
    const doc = {
      type: 'doc',
      content: [
        { type: 'heading', attrs: { level: 3 }, content: [{ type: 'text', text: 'Title' }] },
        { type: 'paragraph', content: [{ type: 'text', text: 'Bold', marks: [{ type: 'bold' }] }, { type: 'hardBreak' }, { type: 'text', text: 'next' }] },
        { type: 'bulletList', content: [{ type: 'listItem', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'item' }] }] }] },
        { type: 'horizontalRule' },
      ],
    };
    expect(docToText(doc)).toBe('Title\n\nBold\nnext\n\nitem');
    expect(docToText(null)).toBe('');
    expect(docToText(textToDoc('A\n\nB\nC'))).toBe('A\n\nB\nC');
  });

  it('reads a template into a draft of both formats, and sends the bodies of its format only', () => {
    const text = draftOf(RECEIVED);
    expect(text.rich.en).toEqual(textToDoc('Hello,\n\nWe received {{key}}.'));
    expect(bodyOf(text)).toEqual({
      format: 'text',
      subjectTranslations: RECEIVED.subjectTranslations,
      bodyTranslations: RECEIVED.bodyTranslations,
    });
    const rich = draftOf(COMMENTED);
    expect(rich.text.fr).toBe('{{comment}}');
    expect(bodyOf(rich).bodyTranslations).toEqual({ fr: RICH_DOC, en: RICH_DOC });
  });
});

describe('PortalEmailsTab', () => {
  async function open(templates: object = TEMPLATES, status = 200) {
    localStorage.clear();
    TestBed.configureTestingModule({
      providers: [
        provideRouter(
          [{ path: 'portals/:id', component: PortalSettingsPage, children: [{ path: 'emails', component: PortalEmailsTab }] }],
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
        await new Promise((resolve) => setTimeout(resolve, 10));
        TestBed.tick();
      }
    };
    const reply = async (match: (url: string, method: string) => boolean, body: object | null, code = 200): Promise<TestRequest> => {
      let request: TestRequest | undefined;
      for (let i = 0; i < 50 && !request; i++) {
        [request] = http.match((r) => match(r.urlWithParams, r.method));
        if (!request) await new Promise((resolve) => setTimeout(resolve, 20));
      }
      if (!request) throw new Error(`no matching request among ${http.match(() => true).map((r) => `${r.request.method} ${r.request.urlWithParams}`).join(', ') || 'none'}`);
      request.flush(body, { status: code, statusText: code < 400 ? 'OK' : 'Error' });
      await settle();
      return request;
    };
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
    const harness = await RouterTestingHarness.create();
    await harness.navigateByUrl(`/portals/${SUPPORT.id}/emails`);
    await reply((url, method) => url === `/api/v1/portals/${SUPPORT.id}` && method === 'GET', SUPPORT);
    await reply((url, method) => url === BASE && method === 'GET', templates, status);
    const tab = () => document.body.querySelector('app-portal-emails-tab')!;
    const panel = (notice: string) => tab().querySelector(`mat-expansion-panel[data-notice="${notice}"]`)!;
    const expand = async (notice: string) => click(panel(notice).querySelector('mat-expansion-panel-header'));
    const field = (notice: string, name: string) => panel(notice).querySelector(`[data-field="${name}"]`);
    const button = (notice: string, selector: string) => panel(notice).querySelector<HTMLButtonElement>(selector);
    const toggle = (notice: string, label: string) =>
      Array.from(panel(notice).querySelectorAll('mat-button-toggle button')).find((b) => text(b) === label) ?? null;
    const dialog = () => Array.from(document.body.querySelectorAll('mat-dialog-container')).at(-1) ?? document.body;
    const closed = async () => {
      await new Promise((resolve) => setTimeout(resolve, 200));
      await settle();
    };
    return { http, harness, reply, settle, text, click, type, tab, panel, expand, field, button, toggle, dialog, closed };
  }

  afterEach(() => {
    TestBed.inject(MatDialog).closeAll();
    TestBed.inject(HttpTestingController).verify();
  });

  it('shows one panel per email, default or customized, with its variables and form', async () => {
    const { tab, panel, text, expand, field, harness } = await open();
    expect(text(tab().querySelector('.intro'))).toContain('Requesters receive these emails');
    expect(Array.from(tab().querySelectorAll('mat-panel-title')).map((t) => text(t))).toEqual(['Request received', 'Status changed', 'New reply']);
    expect(text(panel('received').querySelector('.state'))).toBe('Default');
    expect(text(panel('commented').querySelector('.state'))).toBe('Customized');

    await expand('received');
    expect(Array.from(panel('received').querySelectorAll('.variables-list li')).map((li) => text(li))).toEqual([
      '{{portal}} name of the portal',
      '{{key}} key of the request',
      '{{summary}} summary of the request',
      '{{status}} its public status',
    ]);
    expect((field('received', 'subject-en') as HTMLInputElement).value).toBe('Request {{key}} received');
    expect((field('received', 'body-fr') as HTMLTextAreaElement).value).toBe('Bonjour,\n\nNous avons reçu {{key}}.');
    // The default: nothing to reset, nothing to save yet.
    expect(panel('received').querySelector('.reset-button')).toBeNull();
    expect(panel('received').querySelector<HTMLButtonElement>('.save-button')!.disabled).toBe(true);
    expect(await axeViolations(harness.routeNativeElement!.parentElement!)).toEqual([]);
  });

  it('saves a template edited, then reads the templates again', async () => {
    const { expand, field, type, click, button, reply, panel, text } = await open();
    await expand('received');
    await type(field('received', 'subject-en'), 'Got {{key}}');
    expect(text(panel('received').querySelector('.unsaved'))).toBe('Unsaved changes');
    await click(button('received', '.save-button'));
    const saved = await reply((url, method) => url === `${BASE}/received` && method === 'PUT', { ...RECEIVED, customized: true });
    expect(saved.request.body).toEqual({
      format: 'text',
      subjectTranslations: { fr: 'Demande {{key}} reçue', en: 'Got {{key}}' },
      bodyTranslations: RECEIVED.bodyTranslations,
    });
    await reply((url, method) => url === BASE && method === 'GET', { items: [{ ...RECEIVED, customized: true, subjectTranslations: { fr: 'Demande {{key}} reçue', en: 'Got {{key}}' } }, STATUS, COMMENTED] });
    expect(text(panel('received').querySelector('[role="status"]'))).toBe('The template is saved: requesters receive it from now on.');
    expect(text(panel('received').querySelector('.state'))).toBe('Customized');
  });

  it('checks the required fields before sending', async () => {
    const { expand, field, type, click, button, panel, text, http } = await open();
    await expand('status_changed');
    await type(field('status_changed', 'subject-fr'), '');
    await click(button('status_changed', '.save-button'));
    expect(text(panel('status_changed').querySelector('mat-error'))).toBe('This field is required.');
    expect(http.match((r) => r.method === 'PUT')).toEqual([]);
  });

  it('switches a template to rich text, carrying its bodies over', async () => {
    const { expand, toggle, click, button, reply, panel } = await open();
    await expand('status_changed');
    await click(toggle('status_changed', 'Rich text'));
    expect(panel('status_changed').querySelectorAll('ui-rich-text-editor').length).toBe(2);
    expect(panel('status_changed').querySelector('textarea')).toBeNull();
    await click(button('status_changed', '.save-button'));
    const saved = await reply((url, method) => url === `${BASE}/status_changed` && method === 'PUT', { ...STATUS, customized: true });
    expect(saved.request.body).toEqual({
      format: 'rich',
      subjectTranslations: STATUS.subjectTranslations,
      bodyTranslations: { fr: textToDoc('Statut : {{status}}'), en: textToDoc('Status: {{status}}') },
    });
    await reply((url, method) => url === BASE && method === 'GET', TEMPLATES);
  });

  it('previews a template in the language chosen, and shows the errors on their fields', async () => {
    const { expand, toggle, click, button, reply, panel, text } = await open();
    await expand('received');
    await click(toggle('received', 'EN'));
    await click(button('received', '.preview-button'));
    const asked = await reply((url, method) => url === `${BASE}/received/preview` && method === 'POST', {
      subject: 'Request SUP-42 received',
      html: '<p>Hello,</p><p>We received <strong>SUP-42</strong>.</p><p><a href="https://acme.example/portal/it-support/requests/SUP-42">View my request</a></p>',
      text: 'Hello,',
    });
    expect((asked.request.body as { locale: string }).locale).toBe('en');
    expect(text(panel('received').querySelector('.preview-subject'))).toBe('Subject Request SUP-42 received');
    const body = panel('received').querySelector('.preview-body')!;
    expect(body.querySelector('strong')?.textContent).toBe('SUP-42');
    expect(body.querySelector('a')?.getAttribute('href')).toBe('https://acme.example/portal/it-support/requests/SUP-42');

    await click(button('received', '.preview-button'));
    await reply(
      (url, method) => url === `${BASE}/received/preview` && method === 'POST',
      problem(400, 'validation_failed', [{ field: 'bodyTranslations.en', code: 'unknown_variable' }]),
      400,
    );
    expect(panel('received').querySelector('.preview')).toBeNull();
    expect(Array.from(panel('received').querySelectorAll('mat-error')).map((e) => text(e))).toEqual(['Uses a variable this email does not offer.']);
  });

  it('resets a customized template after confirmation', async () => {
    const { expand, click, button, dialog, text, closed, reply, panel } = await open();
    await expand('commented');
    expect(panel('commented').querySelectorAll('ui-rich-text-editor').length).toBe(2);
    await click(button('commented', '.reset-button'));
    expect(text(dialog().querySelector('h2'))).toBe('Use the default template?');
    const confirm = Array.from(dialog().querySelectorAll('button')).find((b) => text(b) === 'Use the default template') ?? null;
    await click(confirm);
    await closed();
    await reply((url, method) => url === `${BASE}/commented` && method === 'DELETE', null, 204);
    await reply((url, method) => url === BASE && method === 'GET', { items: [RECEIVED, STATUS, { ...COMMENTED, customized: false, format: 'text', bodyTranslations: { fr: '{{comment}}', en: '{{comment}}' } }] });
    expect(text(panel('commented').querySelector('[role="status"]'))).toBe('The default template is used again.');
    expect(panel('commented').querySelector('textarea')).not.toBeNull();
  });

  it('says when the templates cannot be read', async () => {
    const { tab } = await open(problem(500, 'internal'), 500);
    expect(tab().querySelector('ui-error-state')).not.toBeNull();
  });
});
