/**
 * Integration tests of the "Themes" tab, the "Theme" card of My account and
 * the theme editor, with the API mocked at the HTTP level and the real
 * translations.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { Type } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { MatDialog } from '@angular/material/dialog';
import { MyThemes, Theme, ThemeList, provideApi, provideMaterialDefaults } from 'ui';
import { derivedPalettes } from 'ui/custom-theme';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { ThemesTab } from '../admin/themes-tab';
import { MyThemesCard } from './my-themes-card';

const FOREST: Theme = { id: 'f', name: 'Forest', mode: 'simple', corners: 'sharp', primaryColor: '#2e7d32', accentColor: '#ff8f00', version: 2 };
const LIST: ThemeList = { items: [FOREST], default: { kind: 'standard' }, limit: 50, canManage: true };
const MINE: MyThemes = { items: [], choice: { kind: 'default' }, limit: 10 };

async function open(screen: Type<unknown>, list = LIST, mine = MINE) {
  localStorage.clear();
  TestBed.configureTestingModule({
    providers: [provideApi(), provideHttpClientTesting(), provideI18nTesting(), provideMaterialDefaults()],
  });
  const http = TestBed.inject(HttpTestingController);
  const fixture = TestBed.createComponent(screen);
  document.body.append(fixture.nativeElement);
  const settle = async () => {
    for (let i = 0; i < 4; i++) {
      await new Promise((resolve) => setTimeout(resolve));
      TestBed.tick();
    }
  };
  const reply = async (method: string, url: string, body: object | null, status = 200): Promise<TestRequest> => {
    const request = await vi.waitFor(() => http.expectOne((r) => r.method === method && r.url === url));
    request.flush(body, { status, statusText: status < 400 ? 'OK' : 'Error' });
    await settle();
    return request;
  };
  const lists = async (nextList = list, nextMine = mine) => {
    await reply('GET', '/api/v1/themes', nextList);
    await reply('GET', '/api/v1/me/themes', nextMine);
  };
  await settle();
  await lists();
  const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim();
  const button = (label: string, within: ParentNode = document) =>
    Array.from(within.querySelectorAll('button')).find((b) => b.getAttribute('aria-label') === label || text(b)?.endsWith(label))!;
  const click = async (element: Element) => {
    (element as HTMLElement).click();
    await settle();
  };
  const dialog = () => vi.waitFor(() => {
    TestBed.tick();
    const found = Array.from(document.querySelectorAll('mat-dialog-container')).at(-1);
    expect(found?.querySelector('h2')).toBeTruthy();
    return found!;
  });
  const type = async (within: Element, selector: string, value: string) => {
    const input = within.querySelector<HTMLInputElement>(selector)!;
    input.value = value;
    input.dispatchEvent(new Event('input'));
    await settle();
  };
  const choose = async (label: string) => {
    await click(fixture.nativeElement.querySelector('.mat-mdc-select-trigger'));
    await click(Array.from(document.querySelectorAll('mat-option')).find((o) => text(o) === label)!);
  };
  /** The message shown once an action is done. */
  const says = (within: Element, message: string) =>
    vi.waitFor(() => {
      TestBed.tick();
      expect(text(within.querySelector('[role="status"]'))).toBe(message);
    });
  const page = fixture.nativeElement as HTMLElement;
  return { page, reply, lists, text, button, click, dialog, type, choose, says };
}

describe('themes screens', () => {
  afterEach(() => {
    TestBed.inject(MatDialog).closeAll();
    TestBed.inject(HttpTestingController).verify();
    document.documentElement.removeAttribute('style');
  });

  it('lists the organization’s themes and sets the default', async () => {
    const { page, text, reply, choose, says } = await open(ThemesTab);
    expect(text(page.querySelector('app-theme-list .text'))).toBe('Forest Simple · Sharp');
    expect(page.querySelector('.mark')).toBeNull();
    expect(await axeViolations(page)).toEqual([]);
    await choose('Forest');
    const saved = await reply('PUT', '/api/v1/theme-default', { kind: 'organization', themeId: 'f' });
    expect(saved.request.body).toEqual({ kind: 'organization', themeId: 'f' });
    expect(text(page.querySelector('.mark'))).toBe('Default');
    await says(page, 'Default theme saved.');
  });

  it('creates a simple theme for the organization', async () => {
    const { page, text, reply, lists, button, click, dialog, type, says } = await open(ThemesTab, { ...LIST, items: [] });
    expect(text(page.querySelector('ui-empty-state'))).toContain('No theme yet');
    await click(button('New theme'));
    const editor = await dialog();
    expect(await axeViolations(editor)).toEqual([]);
    // Nothing is sent without a name, nor with a color that is none.
    await click(button('Save', editor));
    expect(text(editor.querySelector('mat-error'))).toBe('This field is required.');
    await type(editor, '[data-field="name"]', ' Forest ');
    await type(editor, '[data-color="primaryColor"]', 'green');
    await click(button('Save', editor));
    expect(text(editor.querySelector('[role="alert"]'))).toBe('Fix the colors marked before saving.');
    await type(editor, '[data-color="primaryColor"]', '#2e7d32');
    await click(button('Sharp', editor));
    await click(button('Save', editor));
    const created = await reply('POST', '/api/v1/themes', FOREST, 201);
    expect(created.request.body).toEqual({
      name: 'Forest', mode: 'simple', corners: 'sharp', primaryColor: '#2e7d32', accentColor: null, colors: null,
    });
    expect(created.request.headers.get('Idempotency-Key')).toBeTruthy();
    await lists(LIST);
    await says(page, 'Theme “Forest” saved.');
    expect(page.querySelectorAll('app-theme-list li')).toHaveLength(1);
  });

  it('starts the advanced mode from the simple colors, and refuses what is unreadable', async () => {
    const { text, reply, lists, button, click, dialog, type } = await open(ThemesTab);
    await click(button('Edit Forest'));
    const editor = await dialog();
    await click(button('Advanced', editor));
    const colors = derivedPalettes('#2e7d32', '#ff8f00');
    const field = (name: string) => editor.querySelector<HTMLInputElement>(`[data-color="${name}"]`)!;
    expect(field('background').value).toBe(colors.light.background);
    await click(button('Dark', editor));
    expect(field('background').value).toBe(colors.dark.background);
    await type(editor, '[data-color="text"]', '#333333');
    expect(text(field('text').closest('app-color-field')!.querySelector('mat-error'))).toMatch(
      /^Contrast of 1(\.\d)? with “Background”: at least 4\.5 is needed\.$/,
    );
    expect(text(editor.querySelector('[data-palette="dark"]'))).toBe('Dark (1 to fix)');
    // Saving shows the mode to fix.
    await click(button('Light', editor));
    await click(button('Save', editor));
    expect(field('text').value).toBe('#333333');
    await type(editor, '[data-color="text"]', '#ffffff');
    expect(await axeViolations(editor)).toEqual([]);
    await click(button('Save', editor));
    const saved = await reply('PUT', '/api/v1/themes/f', { ...FOREST, version: 3 });
    expect(saved.request.headers.get('If-Match')).toBe('"2"');
    expect(saved.request.body.colors).toEqual({ light: colors.light, dark: { ...colors.dark, text: '#ffffff' } });
    await lists();
  });

  it('says which name is taken', async () => {
    const { text, reply, button, click, dialog, type } = await open(ThemesTab);
    await click(button('New theme'));
    const editor = await dialog();
    await type(editor, '[data-field="name"]', 'Forest');
    await click(button('Save', editor));
    await reply('POST', '/api/v1/themes', { status: 409, code: 'theme.name_taken', errors: [{ field: 'name', code: 'taken' }] }, 409);
    expect(text(editor.querySelector('mat-error'))).toBe('This value is already used.');
  });

  it('deletes a theme once confirmed', async () => {
    const { page, reply, lists, button, click, dialog, says } = await open(ThemesTab);
    await click(button('Delete Forest'));
    await click(button('Delete', await dialog()));
    const deleted = await reply('DELETE', '/api/v1/themes/f', null, 204);
    expect(deleted.request.headers.get('If-Match')).toBe('"2"');
    await lists({ ...LIST, items: [] });
    await says(page, 'Theme “Forest” deleted.');
  });

  it('creates a theme of one’s own and applies it', async () => {
    const { page, text, reply, lists, button, click, dialog, type, says } = await open(MyThemesCard);
    expect(await axeViolations(page)).toEqual([]);
    await click(button('New theme'));
    const editor = await dialog();
    await type(editor, '[data-field="name"]', 'Night');
    await click(button('Save', editor));
    const night = { ...FOREST, id: 'n', name: 'Night', version: 1 };
    await reply('POST', '/api/v1/me/themes', night, 201);
    await lists(LIST, { ...MINE, items: [night] });
    const choice = { kind: 'personal', themeId: 'n' };
    expect((await reply('PUT', '/api/v1/me/theme-choice', choice)).request.body).toEqual(choice);
    expect(text(page.querySelector('.mark'))).toBe('In use');
    await says(page, 'Theme “Night” created and applied.');
    expect(document.documentElement.dataset['customTheme']).toBe('n:1');
  });

  it('chooses a theme of the organization, and stops at the limit', async () => {
    const { page, text, reply, choose, button } = await open(MyThemesCard, LIST, { ...MINE, items: [{ ...FOREST, id: 'n', name: 'Night' }], limit: 1 });
    expect(button('New theme')).toBeUndefined();
    expect(text(page)).toContain('You have reached the limit of 1 themes');
    await choose('Forest');
    const choice = { kind: 'organization', themeId: 'f' };
    expect((await reply('PUT', '/api/v1/me/theme-choice', choice)).request.body).toEqual(choice);
    expect(text(page.querySelector('.mat-mdc-select-value'))).toBe('Forest');
  });
});
