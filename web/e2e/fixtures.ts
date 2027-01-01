import AxeBuilder from '@axe-core/playwright';
import { Page, test as base, expect } from '@playwright/test';

export { expect };

/** The tenant the mocked API returns. */
export const TENANT = {
  id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7a8b',
  slug: 'acme',
  name: 'Acme Industrie',
  defaultLocale: 'fr',
  timeZone: 'Europe/Paris',
};

/** The signed-in member's tenant, in `GET /api/v1/me/memberships`. */
export const MEMBERSHIP = {
  tenantId: TENANT.id,
  slug: TENANT.slug,
  name: TENANT.name,
  url: 'https://acme.planner.example',
  accountType: 'internal',
  tenantRole: 'member',
  current: true,
};

/** The member signed in by default. */
export const SESSION = {
  account: {
    id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7a8c',
    email: 'lucas.bernard@acme.example',
    displayName: 'Lucas Bernard',
    locale: null,
    tenantRole: 'member',
  },
  stage: 'complete',
  platformAdmin: false,
  csrfToken: 'csrf-token',
  expiresAt: '2026-11-17T09:00:00Z',
};

/** The signed-in account, in `GET /api/v1/me`: no preferences of its own. */
export const ME = {
  id: SESSION.account.id,
  email: SESSION.account.email,
  displayName: SESSION.account.displayName,
  locale: null,
  timeZone: null,
  hasPassword: true,
  tenantId: TENANT.id,
  tenantRole: 'member',
  accountType: 'internal',
};

/** `GET /api/v1/about`: the installation's version and user guide, for the help menu. */
export const ABOUT = {
  version: '0.17.0',
  userGuide: {
    en: 'https://intranet.example.org/planner-guide/en/',
    fr: 'https://intranet.example.org/planner-guide/fr/',
  },
};

/** A Problem Details response. */
export function problem(status: number, code: string, errors: object[] = []) {
  return {
    status,
    contentType: 'application/problem+json',
    body: JSON.stringify({ type: `urn:mlbpp:problem:${code}`, title: code, status, code, errors }),
  };
}

/** The modes of the theme menu, with the standard theme or the sharp one. */
export type Theme = 'system' | 'light' | 'dark' | 'sharp-light' | 'sharp-dark';

/**
 * The API a page needs to show the application, mocked: the tenant, the
 * member (signed in unless `signedIn` is false), a quiet real-time stream,
 * nothing unread; and the language and theme of the first load. Tests and
 * the Gantt benchmark route the rest themselves.
 */
export async function mockApi(
  page: Page,
  { language = 'en', theme = 'system', signedIn = true }: { language?: 'fr' | 'en'; theme?: Theme; signedIn?: boolean } = {},
): Promise<void> {
  await page.route('**/api/v1/tenant', (route) => route.fulfill({ json: TENANT }));
  // Themes: none but the product's unless a test says so; the choice is kept.
  let choice: object = { kind: theme.startsWith('sharp-') ? 'sharp' : 'default' };
  await page.route('**/api/v1/themes', (route) =>
    route.fulfill({ json: { items: [], default: { kind: 'standard' }, limit: 50, canManage: true } }),
  );
  await page.route('**/api/v1/me/themes', (route) => route.fulfill({ json: { items: [], choice, limit: 10 } }));
  await page.route('**/api/v1/me/theme-choice', (route) => {
    choice = route.request().postDataJSON();
    return route.fulfill({ json: choice });
  });
  await page.route('**/api/v1/me/memberships', (route) => route.fulfill({ json: [MEMBERSHIP] }));
  await page.route('**/api/v1/me', (route) => route.fulfill({ json: ME }));
  // Languages picked in the menu are saved for the account.
  await page.route('**/api/v1/me/preferences', (route) => route.fulfill({ json: route.request().postDataJSON() }));
  // Real time: an open stream that says nothing, reconnecting slowly (a test may route its own).
  await page.route('**/api/v1/events', (route) =>
    route.fulfill({ status: 200, contentType: 'text/event-stream', body: 'retry: 60000\nid: 1-0\nevent: ready\ndata: {}\n\n' }),
  );
  // The bell of the top app bar: nothing unread unless a test says so.
  await page.route('**/api/v1/me/notifications/unread', (route) => route.fulfill({ json: { total: 0, byTenant: [] } }));
  // The help menu: the installation's user guide in each language.
  await page.route('**/api/v1/about', (route) => route.fulfill({ json: ABOUT }));
  // Dashboards: none unless a test says so.
  await page.route('**/api/v1/dashboards', (route) => route.fulfill({ json: { items: [], openingId: null, homeId: null } }));
  // My account links to the member's resource: none unless a test says so.
  await page.route('**/api/v1/resources/mine', (route) => route.fulfill({ status: 404, json: problem(404, 'not_found') }));
  await page.route('**/api/v1/auth/session', (route) =>
    signedIn ? route.fulfill({ json: SESSION }) : route.fulfill(problem(401, 'unauthenticated')),
  );
  await page.addInitScript(
    ([lang, mode]) => {
      // Only on the first load: later loads keep what the user chose.
      if (!sessionStorage.getItem('e2e.initialized')) {
        localStorage.setItem('mlbpp.language', lang);
        localStorage.setItem('mlbpp.theme', mode);
        sessionStorage.setItem('e2e.initialized', 'true');
      }
    },
    [language, theme.replace('sharp-', '')] as const,
  );
}

/**
 * Pages start with the API mocked (signed in unless `signedIn` is false)
 * and the given language and theme.
 */
export const test = base.extend<{ language: 'fr' | 'en'; theme: Theme; signedIn: boolean }>({
  language: ['en', { option: true }],
  theme: ['system', { option: true }],
  signedIn: [true, { option: true }],
  page: async ({ page, language, theme, signedIn }, use) => {
    await mockApi(page, { language, theme, signedIn });
    await use(page);
  },
});

/** WCAG 2.1 A and AA violations of the page, color contrast included. */
export async function accessibilityViolations(page: Page): Promise<string[]> {
  const results = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa']).analyze();
  return results.violations.map((v) => `${v.id} (${v.impact}): ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`);
}
