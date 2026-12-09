/**
 * Tests of the Appearance tab of a portal's settings (L13-US07), the API
 * mocked at the HTTP level and the real translations: the rules between the
 * portal and the form; picking a preset or a custom brand color, previewed
 * light and dark with the portal's own theming; uploading a logo, scanned
 * before it can be chosen, refused files; the welcome headline; saving with
 * the version read, the API's errors on their fields; accessibility.
 */
import { HttpBackend } from '@angular/common/http';
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { provideRouter, withComponentInputBinding } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { Portal, UPLOAD_BACKEND, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { appearanceBodyOf, appearanceValueOf, logoRefusal, sameAppearance, swatchOf } from './portal-appearance';
import { LOGO_SCAN_POLL, PortalAppearanceTab } from './portal-appearance-tab';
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
const BRANDED: Portal = {
  ...SUPPORT,
  brandColor: '#0b6e4f',
  welcomeTranslations: { fr: 'Comment pouvons-nous vous aider ?', en: 'How can we help?' },
  logo: { id: 'logo-1', width: 240, height: 64 },
};
const BASE = `/api/v1/portals/${SUPPORT.id}`;

function problem(status: number, code: string, errors: object[] = []) {
  return { type: `urn:mlbpp:problem:${code}`, title: code, status, code, errors };
}

function file(name: string, type: string, size = 2048): File {
  return new File([new Uint8Array(size)], name, { type });
}

describe('portal appearance rules', () => {
  it('tells the swatch of a color: none, a preset whatever its case, or another', () => {
    expect(swatchOf('')).toBe('none');
    expect(swatchOf('#0B6E4F')).toBe('#0b6e4f');
    expect(swatchOf('#123456')).toBe('custom');
  });

  it('reads a portal into the form, and sends the color in lower case and the headlines trimmed', () => {
    const value = appearanceValueOf(BRANDED);
    expect(value).toEqual({
      brandColor: '#0b6e4f',
      welcome: { fr: 'Comment pouvons-nous vous aider ?', en: 'How can we help?' },
      logo: { id: 'logo-1', width: 240, height: 64 },
    });
    expect(appearanceBodyOf({ brandColor: '#ABCDEF', welcome: { fr: '  ', en: ' Hello ' }, logo: null })).toEqual({
      brandColor: '#abcdef',
      welcomeTranslations: { en: 'Hello' },
      logoId: null,
    });
    expect(appearanceBodyOf(appearanceValueOf(SUPPORT))).toEqual({ brandColor: null, welcomeTranslations: {}, logoId: null });
    expect(sameAppearance(value, { ...value, welcome: { ...value.welcome, en: 'How can we help? ' } })).toBe(true);
    expect(sameAppearance(value, { ...value, logo: null })).toBe(false);
  });

  it('refuses a logo of another type, empty or over 2 MB before sending it', () => {
    expect(logoRefusal(file('logo.png', 'image/png'))).toBeNull();
    expect(logoRefusal(file('logo.webp', 'image/webp'))).toBeNull();
    expect(logoRefusal(file('logo.svg', 'image/svg+xml'))).toBe('type');
    expect(logoRefusal(file('logo.gif', 'image/gif'))).toBe('type');
    expect(logoRefusal(file('logo.png', 'image/png', 0))).toBe('size');
    expect(logoRefusal(file('logo.png', 'image/png', 2 * 1024 * 1024 + 1))).toBe('size');
  });
});

describe('PortalAppearanceTab', () => {
  async function open(portal: Portal = SUPPORT) {
    localStorage.clear();
    TestBed.configureTestingModule({
      providers: [
        provideRouter(
          [{ path: 'portals/:id', component: PortalSettingsPage, children: [{ path: 'appearance', component: PortalAppearanceTab }] }],
          withComponentInputBinding(),
        ),
        provideApi(),
        provideHttpClientTesting(),
        provideI18nTesting(),
        provideMaterialDefaults(),
        { provide: UPLOAD_BACKEND, useExisting: HttpBackend },
        { provide: LOGO_SCAN_POLL, useValue: { intervalMs: 10, looks: 3 } },
      ],
    });
    const http = TestBed.inject(HttpTestingController);
    const settle = async () => {
      for (let i = 0; i < 3; i++) {
        await new Promise((resolve) => setTimeout(resolve, 10));
        TestBed.tick();
      }
    };
    const reply = async (method: string, url: string, body: object | null, code = 200): Promise<TestRequest> => {
      let request: TestRequest | undefined;
      for (let i = 0; i < 50 && !request; i++) {
        [request] = http.match((r) => r.method === method && r.urlWithParams === url);
        if (!request) await new Promise((resolve) => setTimeout(resolve, 20));
      }
      if (!request) throw new Error(`no ${method} ${url} among ${http.match(() => true).map((r) => `${r.request.method} ${r.request.urlWithParams}`).join(', ') || 'none'}`);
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
    await harness.navigateByUrl(`/portals/${SUPPORT.id}/appearance`);
    await reply('GET', BASE, portal);
    const tab = () => document.body.querySelector('app-portal-appearance-tab')!;
    const swatch = (value: string) => tab().querySelector<HTMLButtonElement>(`mat-button-toggle[data-swatch="${value}"] button`)!;
    const field = (name: string) => tab().querySelector<HTMLInputElement>(`[data-field="${name}"]`);
    const pane = (scheme: string) => tab().querySelector<HTMLElement>(`.sample[data-scheme="${scheme}"]`)!;
    const save = () => click(tab().querySelector('button.save'));
    const pickFile = async (picked: File) => {
      const input = tab().querySelector<HTMLInputElement>('input[type="file"]')!;
      Object.defineProperty(input, 'files', { value: [picked], configurable: true });
      input.dispatchEvent(new Event('change'));
      await settle();
    };
    return { http, reply, settle, text, click, type, tab, swatch, field, pane, save, pickFile };
  }

  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('starts from the product theme, and previews a preset brand color light and dark', async () => {
    const { tab, swatch, pane, click, text } = await open();
    expect(swatch('none').getAttribute('aria-checked')).toBe('true');
    expect(text(swatch('none'))).toBe('Default');
    expect(pane('light').style.getPropertyValue('--mat-sys-primary')).toBe('');
    // Without a headline, the preview shows the portal's name.
    expect(text(pane('light').querySelector('.sample-headline'))).toBe('IT support');
    expect(tab().querySelector('.unsaved')).toBeNull();
    expect(await axeViolations(tab() as HTMLElement)).toEqual([]);

    await click(swatch('#0b6e4f'));
    expect(swatch('#0b6e4f').getAttribute('aria-checked')).toBe('true');
    await vi.waitFor(() => expect(pane('light').style.getPropertyValue('--mat-sys-primary')).toMatch(/^light-dark\(/));
    expect(pane('dark').style.getPropertyValue('--mat-sys-primary')).toBe(pane('light').style.getPropertyValue('--mat-sys-primary'));
    expect(getComputedStyle(pane('dark')).colorScheme).toBe('dark');
    expect(text(tab().querySelector('.unsaved'))).toBe('Unsaved changes');

    // Back to the default: the product's theme again.
    await click(swatch('none'));
    await vi.waitFor(() => expect(pane('light').style.getPropertyValue('--mat-sys-primary')).toBe(''));
    expect(tab().querySelector('.unsaved')).toBeNull();
  });

  it('takes any color as #RRGGBB, picked or typed', async () => {
    const { tab, swatch, field, click, type, text, save, reply } = await open();
    expect(field('brandColor')).toBeNull();
    await click(swatch('custom'));
    expect(field('brandColor')!.value).toBe('#769cdf');
    await type(field('brandColor'), '#12345');
    await save();
    expect(text(tab().querySelector('mat-error'))).toBe('Enter a color as #RRGGBB.');

    const picker = tab().querySelector<HTMLInputElement>('input[type="color"]')!;
    expect(picker.getAttribute('aria-label')).toBe('Pick a color');
    picker.value = '#a1b2c3';
    picker.dispatchEvent(new Event('input'));
    await type(field('brandColor'), '#A1B2C3');
    expect(swatch('custom').getAttribute('aria-checked')).toBe('true');
    await save();
    const saved = await reply('PUT', `${BASE}/appearance`, { ...SUPPORT, brandColor: '#a1b2c3', version: 4 });
    expect(saved.request.body).toEqual({ brandColor: '#a1b2c3', welcomeTranslations: {}, logoId: null });
    expect(saved.request.headers.get('If-Match')).toBe('"3"');
    expect(text(tab().querySelector('[role="status"]'))).toBe('The portal’s appearance is saved.');
    // A color other than the presets: typed in, still.
    expect(swatch('custom').getAttribute('aria-checked')).toBe('true');
    await type(field('brandColor'), '#B3261E');
    expect(field('brandColor')).not.toBeNull();
  });

  it('saves the welcome headlines, previewed in the language of the page', async () => {
    const { field, type, pane, text, save, reply } = await open();
    expect(field('welcome-fr')!.getAttribute('maxlength')).toBe('120');
    await type(field('welcome-fr'), ' Bonjour ');
    expect(text(pane('light').querySelector('.sample-headline'))).toBe('Bonjour');
    await type(field('welcome-en'), 'How can we help?');
    expect(text(pane('dark').querySelector('.sample-headline'))).toBe('How can we help?');
    await save();
    const saved = await reply('PUT', `${BASE}/appearance`, problem(400, 'validation_failed', [{ field: 'welcomeTranslations.en', code: 'too_long' }]), 400);
    expect(saved.request.body).toEqual({ brandColor: null, welcomeTranslations: { fr: 'Bonjour', en: 'How can we help?' }, logoId: null });
    expect(text(field('welcome-en')!.closest('mat-form-field')!.querySelector('mat-error'))).toBe('The text is too long.');
  });

  it('uploads a logo, waits for its scan, then shows and saves it', async () => {
    const { tab, pickFile, reply, text, save, settle } = await open();
    expect(text(tab().querySelector('.logo-frame'))).toBe('No logo');
    await pickFile(file('logo.png', 'image/png'));
    const announced = await reply('POST', `${BASE}/logos`, {
      logo: { id: 'logo-2', status: 'pending', width: null, height: null },
      uploadUrl: '/storage/bucket/logo-2?signature=x',
    });
    expect(announced.request.body).toEqual({ size: 2048, mediaType: 'image/png' });
    expect(text(tab().querySelector('[role="status"]'))).toBe('Uploading and scanning the logo…');
    const put = await reply('PUT', '/storage/bucket/logo-2?signature=x', null);
    expect(put.request.headers.has('X-CSRF-Token')).toBe(false);
    await reply('POST', `${BASE}/logos/logo-2/uploaded`, { id: 'logo-2', status: 'scanning', width: null, height: null });
    await reply('GET', `${BASE}/logos/logo-2`, { id: 'logo-2', status: 'clean', width: 240, height: 64 });
    await settle();
    expect(text(tab().querySelector('.logo-notice'))).toBe('The logo is ready. Save to show it on the portal.');
    const image = tab().querySelector<HTMLImageElement>('.logo-frame img')!;
    expect(image.getAttribute('src')).toBe(`${BASE}/logos/logo-2/content`);
    expect(image.getAttribute('alt')).toBe('Logo of IT support');
    expect(tab().querySelector<HTMLImageElement>('.sample img')!.getAttribute('src')).toBe(`${BASE}/logos/logo-2/content`);
    expect(text(tab().querySelector('button.change-logo'))).toContain('Replace the logo');

    await save();
    const saved = await reply('PUT', `${BASE}/appearance`, { ...SUPPORT, logo: { id: 'logo-2', width: 240, height: 64 }, version: 4 });
    expect(saved.request.body).toEqual({ brandColor: null, welcomeTranslations: {}, logoId: 'logo-2' });
  });

  it('refuses a file of another type or too large, and says when the scan refused it', async () => {
    const { tab, pickFile, reply, text, http } = await open();
    await pickFile(file('logo.svg', 'image/svg+xml'));
    expect(text(tab().querySelector('.logo-notice'))).toBe('Choose a PNG, JPEG or WebP image.');
    await pickFile(file('logo.png', 'image/png', 3 * 1024 * 1024));
    expect(text(tab().querySelector('.logo-notice'))).toBe('The logo must be 2 MB at most.');
    expect(http.match(() => true)).toEqual([]);

    await pickFile(file('logo.jpg', 'image/jpeg'));
    await reply('POST', `${BASE}/logos`, { logo: { id: 'logo-3', status: 'pending', width: null, height: null }, uploadUrl: '/storage/logo-3' });
    await reply('PUT', '/storage/logo-3', null);
    await reply('POST', `${BASE}/logos/logo-3/uploaded`, { id: 'logo-3', status: 'rejected', width: null, height: null });
    expect(text(tab().querySelector('.logo-notice'))).toContain('This file was not accepted');
    expect(tab().querySelector('.logo-frame img')).toBeNull();
  });

  it('removes the logo of a branded portal, and keeps the changes made when the portal is saved elsewhere', async () => {
    const { tab, click, text, save, reply, swatch, field } = await open(BRANDED);
    expect(swatch('#0b6e4f').getAttribute('aria-checked')).toBe('true');
    expect(field('welcome-en')!.value).toBe('How can we help?');
    expect(tab().querySelector('.logo-frame img')!.getAttribute('src')).toBe(`${BASE}/logos/logo-1/content`);
    await click(tab().querySelector('button.remove-logo'));
    expect(text(tab().querySelector('.logo-frame'))).toBe('No logo');
    expect(text(tab().querySelector('.unsaved'))).toBe('Unsaved changes');
    await save();
    const conflict = await reply('PUT', `${BASE}/appearance`, problem(409, 'portal.logo_not_scanned'), 409);
    expect(conflict.request.body).toEqual({
      brandColor: '#0b6e4f',
      welcomeTranslations: { fr: 'Comment pouvons-nous vous aider ?', en: 'How can we help?' },
      logoId: null,
    });
    expect(text(tab().querySelector('[role="alert"]'))).toBe('This logo is not ready: it is still being scanned, or it was refused.');
    expect(await axeViolations(tab() as HTMLElement)).toEqual([]);
  });
});
