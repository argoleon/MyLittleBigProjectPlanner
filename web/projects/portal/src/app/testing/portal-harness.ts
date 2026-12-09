/**
 * The request portal booted for tests: its shell and real routes, the API
 * mocked at the HTTP level, the real translations. Answers wait for the
 * request they answer, which resources send once the page renders. The
 * shell asks for the portal's appearance on every page: it is answered on
 * its own (`BRANDING`, or the test's), whenever the page settles.
 */
import { HttpBackend } from '@angular/common/http';
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { Router, provideRouter, withComponentInputBinding, withRouterConfig } from '@angular/router';
import { LEAVE_APPLICATION, PortalBranding, PortalSite, UPLOAD_BACKEND, provideApi, provideMaterialDefaults } from 'ui';
import { provideI18nTesting } from 'ui/testing';

import { App } from '../app';
import { routes } from '../app.routes';

/** A public portal, its visitor signed in. */
export const SITE: PortalSite = {
  slug: 'it-support',
  name: 'IT support',
  visibility: 'public',
  anonymousEnabled: false,
  selfSignupEnabled: false,
  preview: false,
  welcomeTranslations: {},
  viewer: { name: 'Marie Roche', internal: false },
};

/** The appearance of a portal without brand color nor logo. */
export const BRANDING: PortalBranding = { name: 'IT support', brandColor: null, logo: null };

/** The same portal for a visitor without an account. */
export const SIGNED_OUT: PortalSite = { ...SITE, viewer: null };

export function problem(status: number, code: string, errors: object[] = []) {
  return { type: `urn:mlbpp:problem:${code}`, title: code, status, code, errors };
}

export interface Portal {
  fixture: ComponentFixture<App>;
  http: HttpTestingController;
  router: Router;
  /** Addresses the page left for with a full load. */
  left: string[];
  /** The page (shell included). */
  element: HTMLElement;
  /** Text of the first element matching `selector`, spaces collapsed. */
  text(selector: string): string | undefined;
  /** Waits for the request `method url`, answers it, lets the page settle. */
  respond(method: string, url: string, body: unknown, status?: number): Promise<TestRequest>;
  /** Waits for the request `method url`, without answering it. */
  expect(method: string, url: string): Promise<TestRequest>;
  settle(): Promise<void>;
}

/**
 * Opens `url` of the portal app (`/<slug>/…`, the portal's base left out).
 * `branding`: the portal's appearance (default `BRANDING`); null: 404.
 */
export async function openPortal(url: string, options: { branding?: PortalBranding | null } = {}): Promise<Portal> {
  localStorage.clear();
  const left: string[] = [];
  TestBed.configureTestingModule({
    providers: [
      provideRouter(routes, withComponentInputBinding(), withRouterConfig({ paramsInheritanceStrategy: 'always' })),
      provideApi(),
      provideHttpClientTesting(),
      provideI18nTesting({ appNameKey: 'app.portalName' }),
      provideMaterialDefaults(),
      { provide: LEAVE_APPLICATION, useValue: (to: string) => left.push(to) },
      { provide: UPLOAD_BACKEND, useExisting: HttpBackend },
    ],
  });
  const fixture = TestBed.createComponent(App);
  const router = TestBed.inject(Router);
  const http = TestBed.inject(HttpTestingController);
  const element = fixture.nativeElement as HTMLElement;
  const branding = (r: { method: string; urlWithParams: string }) =>
    r.method === 'GET' && /^\/api\/v1\/portal\/[^/]+\/branding$/.test(r.urlWithParams);
  const answerBranding = () => {
    for (const request of http.match(branding)) {
      if (options.branding === null) request.flush(problem(404, 'not_found'), { status: 404, statusText: 'Not Found' });
      else request.flush(options.branding ?? BRANDING);
    }
  };
  // Not `whenStable`: a resource waiting for its answer keeps the page unstable.
  const settle = async () => {
    for (let i = 0; i < 5; i++) {
      await new Promise((resolve) => setTimeout(resolve));
      answerBranding();
      TestBed.tick();
    }
  };
  const find = async (method: string, url: string): Promise<TestRequest> => {
    for (let i = 0; i < 100; i++) {
      answerBranding();
      const [request] = http.match((r) => r.method === method && r.urlWithParams === url);
      if (request) return request;
      await new Promise((resolve) => setTimeout(resolve, 10));
      TestBed.tick();
    }
    throw new Error(`no request ${method} ${url}`);
  };
  await router.navigateByUrl(url);
  await settle();
  return {
    fixture,
    http,
    router,
    left,
    element,
    text: (selector) => element.querySelector(selector)?.textContent?.replace(/\s+/g, ' ').trim(),
    respond: async (method, url, body, status = 200) => {
      const request = await find(method, url);
      request.flush(body as object | null, { status, statusText: status < 400 ? 'OK' : 'Error' });
      await settle();
      return request;
    },
    expect: find,
    settle,
  };
}
