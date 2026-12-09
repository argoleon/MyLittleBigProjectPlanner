/**
 * Tests of a portal opened by its address (L13-US01–US03), the API mocked
 * at the HTTP level and the real translations: the portal let in, its home
 * with request types in the visitor's language, each opening its form, and
 * My requests or a way to sign in; its welcome headline (L13-US07) in the
 * visitor's language; previewed by a tenant admin; unknown or
 * unpublished, sign-in required, access denied, another failure;
 * accessibility.
 */
import { HttpTestingController } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { ApiProblem, LocaleService } from 'ui';
import { axeViolations } from 'ui/testing';

import { SIGNED_OUT, SITE, openPortal, problem } from '../testing/portal-harness';
import { refusalOf } from './portal-site-page';

const REQUEST_TYPES = {
  items: [
    { id: 'rt-1', name: 'Report an incident', description: 'Something does not work.', icon: 'report', fields: [] },
    { id: 'rt-2', name: 'Ask a question', icon: 'help', fields: [] },
  ],
};

/** The portal's home, the portal and its request types answered. */
async function home(site: object = SITE, requestTypes: object = REQUEST_TYPES) {
  const portal = await openPortal('/it-support');
  await portal.respond('GET', '/api/v1/portal/it-support', site);
  const listed = await portal.respond('GET', '/api/v1/portal/it-support/request-types', requestTypes);
  return { ...portal, language: listed.request.headers.get('Accept-Language') };
}

describe('PortalSitePage and its home', () => {
  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('shows the portal the visitor is let in, with its request types in their language, each opening its form', async () => {
    const { element, text, language } = await home();
    expect(text('main h1')).toBe('IT support');
    expect(document.title).toBe('Home · Request portal');
    expect(element.querySelector('main [role="status"]')).toBeNull();
    expect(language).toBe('en');
    expect(text('#request-types-title')).toBe('Choose a request type');
    const cards = Array.from(element.querySelectorAll<HTMLAnchorElement>('a.request-type'));
    expect(cards.map((card) => Array.from(card.children).map((part) => part.textContent?.trim()))).toEqual([
      ['report', 'Report an incident', 'Something does not work.'],
      ['help', 'Ask a question'],
    ]);
    expect(cards.map((card) => card.getAttribute('href'))).toEqual(['/it-support/new/rt-1', '/it-support/new/rt-2']);
    // Signed in: their requests, beside.
    expect(text('aside h2')).toBe('My requests');
    expect(element.querySelector('aside a')?.getAttribute('href')).toBe('/it-support/requests');
    expect(await axeViolations(element)).toEqual([]);
  });

  it('welcomes the visitor with the portal\'s headline in their language, else another one', async () => {
    const welcomed = { ...SITE, welcomeTranslations: { fr: 'Comment pouvons-nous vous aider ?', en: 'How can we help?' } };
    const { respond, text, fixture } = await openPortal('/it-support');
    await respond('GET', '/api/v1/portal/it-support', welcomed);
    await respond('GET', '/api/v1/portal/it-support/request-types', REQUEST_TYPES);
    expect(text('main h1')).toBe('How can we help?');
    TestBed.inject(LocaleService).use('fr');
    await respond('GET', '/api/v1/portal/it-support/request-types', REQUEST_TYPES);
    await fixture.whenStable();
    expect(text('main h1')).toBe('Comment pouvons-nous vous aider ?');

    TestBed.resetTestingModule();
    const french = await openPortal('/it-support');
    await french.respond('GET', '/api/v1/portal/it-support', { ...SITE, welcomeTranslations: { fr: 'Bonjour' } });
    await french.respond('GET', '/api/v1/portal/it-support/request-types', REQUEST_TYPES);
    expect(french.text('main h1')).toBe('Bonjour');
  });

  it('lists the request types again in the language the visitor picks', async () => {
    const { respond, text } = await home();
    TestBed.inject(LocaleService).use('fr');
    const listed = await respond('GET', '/api/v1/portal/it-support/request-types', {
      items: [{ id: 'rt-1', name: 'Signaler un incident', icon: 'report', fields: [] }],
    });
    expect(listed.request.headers.get('Accept-Language')).toBe('fr');
    expect(text('a.request-type .request-type-name')).toBe('Signaler un incident');
    expect(text('#request-types-title')).toBe('Choisissez un type de demande');
  });

  it('offers a visitor without an account to sign in, coming back to the portal', async () => {
    const { element, text } = await home(SIGNED_OUT);
    expect(text('aside h2')).toBe('Have an account?');
    expect(element.querySelector('aside a')?.getAttribute('href')).toBe('/it-support/sign-in?returnUrl=%2Fit-support');
    expect(await axeViolations(element)).toEqual([]);
  });

  it('says when the portal has no request type yet, or when they do not load', async () => {
    const { text } = await home(SITE, { items: [] });
    expect(text('main ui-empty-state')).toContain('No request type yet');

    TestBed.resetTestingModule();
    const failed = await openPortal('/it-support');
    await failed.respond('GET', '/api/v1/portal/it-support', SITE);
    await failed.respond('GET', '/api/v1/portal/it-support/request-types', problem(500, 'internal'), 500);
    expect(failed.element.querySelector('main ui-error-state button')).not.toBeNull();
  });

  it('says a tenant admin sees an unpublished portal as a preview', async () => {
    const { text } = await home({ ...SITE, preview: true });
    expect(text('main [role="status"]')).toBe("Preview: this portal is not published, only the organization's admins see it.");
  });

  it('says why the portal does not open', async () => {
    // An unknown or unpublished portal shows nothing of itself in the bar; a
    // published one shows whose it is (L13-US07), even to those it refuses.
    const cases: [number, string, string, string][] = [
      [404, 'not_found', 'Portal not found', 'Request portal'],
      [401, 'portal.sign_in_required', 'Sign in to open this portal.', 'IT support'],
      [403, 'portal.access_denied', 'Your account does not give access to this portal.', 'IT support'],
    ];
    for (const [status, code, title, bar] of cases) {
      TestBed.resetTestingModule();
      const { element, text, respond } = await openPortal('/it-support', { branding: status === 404 ? null : undefined });
      await respond('GET', '/api/v1/portal/it-support', problem(status, code), status);
      expect(text('main [role="heading"]')).toBe(title);
      expect(element.querySelector('main [aria-level="1"]')).not.toBeNull();
      expect(text('header .brand-name')).toBe(bar);
      expect(await axeViolations(element)).toEqual([]);
    }
  });

  it('leads to sign in when the portal requires it', async () => {
    const { element, respond } = await openPortal('/it-support/requests');
    await respond('GET', '/api/v1/portal/it-support', problem(401, 'portal.sign_in_required'), 401);
    expect(element.querySelector('main a.sign-in')?.getAttribute('href')).toBe('/it-support/sign-in?returnUrl=%2Fit-support%2Frequests');
  });

  it('offers to retry after another failure', async () => {
    const { element, respond } = await openPortal('/it-support');
    await respond('GET', '/api/v1/portal/it-support', problem(500, 'internal'), 500);
    expect(element.querySelector('main ui-error-state button')).not.toBeNull();
  });
});

describe('refusalOf', () => {
  it('tells refusals from other failures', () => {
    expect(refusalOf(new ApiProblem(404, 'not_found', 'x'))).toBe('not_found');
    expect(refusalOf(new ApiProblem(401, 'portal.sign_in_required', 'x'))).toBe('sign_in');
    expect(refusalOf(new ApiProblem(403, 'portal.access_denied', 'x'))).toBe('denied');
    expect(refusalOf(new ApiProblem(401, 'unauthenticated', 'x'))).toBeNull();
    expect(refusalOf(new Error('boom'))).toBeNull();
  });
});
