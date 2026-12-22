/**
 * Tests of the help menu (L17-US06), the API mocked at the HTTP level: the
 * user guide of the installation in the interface's language, the API
 * documentation, both in a new tab; the latest release's guide while the
 * API has not answered or if it fails.
 */
import { TestbedHarnessEnvironment } from '@angular/cdk/testing/testbed';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { MatMenuHarness } from '@angular/material/menu/testing';

import { provideApi } from '../api/provide-api';
import { LocaleService } from '../i18n/locale.service';
import { axeViolations } from '../testing/axe';
import { provideI18nTesting } from '../testing/i18n-testing';
import { API_DOCS_PATH, FALLBACK_USER_GUIDE, HelpMenu } from './help-menu';

const GUIDES = {
  en: 'https://intranet.example.org/guide/0.17.0/en/',
  fr: 'https://intranet.example.org/guide/0.17.0/fr/',
};

function setUp() {
  localStorage.clear();
  TestBed.configureTestingModule({ providers: [provideI18nTesting(), provideApi(), provideHttpClientTesting()] });
  const fixture = TestBed.createComponent(HelpMenu);
  const http = TestBed.inject(HttpTestingController);
  return { fixture, http };
}

/** The menu once `GET /api/v1/about` answered (the fixture is stable then). */
async function answered(fixture: ComponentFixture<HelpMenu>, http: HttpTestingController, status = 200) {
  // The resource sends its request once rendered.
  fixture.detectChanges();
  let request = http.match('/api/v1/about')[0];
  for (let i = 0; !request && i < 50; i++) {
    await new Promise((resolve) => setTimeout(resolve, 10));
    request = http.match('/api/v1/about')[0];
  }
  if (!request) throw new Error('GET /api/v1/about was not sent');
  if (status === 200) request.flush({ version: '0.17.0', userGuide: GUIDES });
  else request.flush({ status }, { status, statusText: 'Server Error' });
  await fixture.whenStable();
  return TestbedHarnessEnvironment.loader(fixture).getHarness(MatMenuHarness);
}

/** The menu's links: accessible name, address, target and rel. */
async function links(menu: MatMenuHarness) {
  await menu.open();
  const items = await menu.getItems();
  return Promise.all(
    items.map(async (item) => {
      const host = await item.host();
      return {
        text: await item.getText(),
        label: await host.getAttribute('aria-label'),
        href: await host.getAttribute('href'),
        target: await host.getAttribute('target'),
        rel: await host.getAttribute('rel'),
      };
    }),
  );
}

afterEach(() => {
  TestBed.inject(HttpTestingController).verify();
  // The language picked stays in the browser's storage: the next files would read it.
  localStorage.clear();
});

describe('HelpMenu', () => {
  it("opens the installation's user guide and the API documentation in new tabs", async () => {
    const { fixture, http } = setUp();
    const menu = await answered(fixture, http);

    expect(await (await menu.host()).getAttribute('aria-label')).toBe('Help');
    expect(await links(menu)).toEqual([
      {
        text: 'menu_bookUser guide',
        label: 'User guide (opens in a new tab)',
        href: GUIDES.en,
        target: '_blank',
        rel: 'noopener noreferrer',
      },
      {
        text: 'apiAPI documentation',
        label: 'API documentation (opens in a new tab)',
        href: API_DOCS_PATH,
        target: '_blank',
        rel: 'noopener noreferrer',
      },
    ]);
    expect(await axeViolations(fixture.nativeElement.ownerDocument.body)).toEqual([]);
  });

  it('follows the language of the interface', async () => {
    const { fixture, http } = setUp();
    const menu = await answered(fixture, http);
    TestBed.inject(LocaleService).pick('fr');
    await fixture.whenStable();

    const [guide] = await links(menu);
    expect(guide.href).toBe(GUIDES.fr);
    expect(guide.label).toBe('Guide utilisateur (nouvel onglet)');
  });

  it("offers the latest release's guide while the API has not answered, and if it fails", async () => {
    const { fixture, http } = setUp();
    const fallback = FALLBACK_USER_GUIDE.replace('{lang}', 'en');
    // Still waiting for the API: the fixture is not stable, so no harness.
    expect(fixture.componentInstance['userGuide']()).toBe(fallback);

    const menu = await answered(fixture, http, 500);
    expect((await links(menu))[0].href).toBe(fallback);
  });
});
