/**
 * Tests of a portal opened by its address (L13-US01, US02), the API mocked
 * at the HTTP level and the real translations: the portal let in with its
 * request types in the visitor's language, previewed by a tenant admin,
 * unknown or unpublished, sign-in required, access denied, another failure;
 * accessibility.
 */
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { provideRouter, withComponentInputBinding } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { ApiProblem, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { PortalSitePage, refusalOf } from './portal-site-page';

const SITE = {
  slug: 'it-support',
  name: 'IT support',
  visibility: 'public',
  anonymousEnabled: true,
  selfSignupEnabled: false,
  preview: false,
};

function problem(status: number, code: string) {
  return { type: `urn:mlbpp:problem:${code}`, title: code, status, code };
}

const REQUEST_TYPES = {
  items: [
    { id: 'rt-1', name: 'Report an incident', description: 'Something does not work.', icon: 'report', fields: [] },
    { id: 'rt-2', name: 'Ask a question', icon: 'help', fields: [] },
  ],
};

async function open(body: object, status = 200, requestTypes: object = { items: [] }) {
  localStorage.clear();
  TestBed.configureTestingModule({
    providers: [
      provideRouter([{ path: ':slug', component: PortalSitePage }], withComponentInputBinding()),
      provideApi(),
      provideHttpClientTesting(),
      provideI18nTesting({ appNameKey: 'app.portalName' }),
      provideMaterialDefaults(),
    ],
  });
  const harness = await RouterTestingHarness.create();
  await harness.navigateByUrl('/it-support');
  const http = TestBed.inject(HttpTestingController);
  http.expectOne('/api/v1/portal/it-support').flush(body, { status, statusText: status < 400 ? 'OK' : 'Error' });
  let listed: string | null = null;
  if (status < 400) {
    // Once in, the page asks for the request types.
    let requests = http.match('/api/v1/portal/it-support/request-types');
    for (let i = 0; i < 50 && requests.length === 0; i++) {
      await new Promise((resolve) => setTimeout(resolve, 10));
      TestBed.tick();
      requests = http.match('/api/v1/portal/it-support/request-types');
    }
    expect(requests.length).toBe(1);
    listed = requests[0].request.headers.get('Accept-Language');
    requests[0].flush(requestTypes);
  }
  await harness.fixture.whenStable();
  const element = harness.routeNativeElement as HTMLElement;
  const text = (selector: string) => element.querySelector(selector)?.textContent?.replace(/\s+/g, ' ').trim();
  return { element, text, http, listed };
}

describe('PortalSitePage', () => {
  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('shows the portal the visitor is let in, with its request types in their language', async () => {
    const { element, text, listed } = await open(SITE, 200, REQUEST_TYPES);
    expect(text('h1')).toBe('IT support');
    expect(element.querySelector('[role="status"]')).toBeNull();
    expect(listed).toBe('en');
    expect(text('h2')).toBe('Choose a request type');
    const cards = Array.from(element.querySelectorAll('.request-type')).map((t) =>
      Array.from(t.children).map((part) => part.textContent?.trim()),
    );
    expect(cards).toEqual([
      ['report', 'Report an incident', 'Something does not work.'],
      ['help', 'Ask a question'],
    ]);
    expect(await axeViolations(element)).toEqual([]);
  });

  it('says when the portal has no request type yet', async () => {
    const { text } = await open(SITE);
    expect(text('ui-empty-state')).toContain('No request type yet');
  });

  it('says a tenant admin sees an unpublished portal as a preview', async () => {
    const { text } = await open({ ...SITE, preview: true });
    expect(text('[role="status"]')).toBe("Preview: this portal is not published, only the organization's admins see it.");
  });

  it('says why the portal does not open', async () => {
    const cases: [number, string, string][] = [
      [404, 'not_found', 'Portal not found'],
      [401, 'portal.sign_in_required', 'Sign in to open this portal.'],
      [403, 'portal.access_denied', 'Your account does not give access to this portal.'],
    ];
    for (const [status, code, title] of cases) {
      TestBed.resetTestingModule();
      const { element, text } = await open(problem(status, code), status);
      expect(text('[role="heading"]')).toBe(title);
      expect(element.querySelector('h1, [aria-level="1"]')).not.toBeNull();
      expect(await axeViolations(element)).toEqual([]);
    }
  });

  it('offers to retry after another failure', async () => {
    const { element } = await open(problem(500, 'internal'), 500);
    expect(element.querySelector('ui-error-state button')).not.toBeNull();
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
