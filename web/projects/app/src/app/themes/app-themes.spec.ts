/** The themes of the application, with the API mocked at the HTTP level. */
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { AuthService, MyThemes, Theme, ThemeList, ThemeService, provideApi } from 'ui';
import { provideI18nTesting } from 'ui/testing';

import { AppThemes, choiceOf, optionIdOf } from './app-themes';

const FOREST: Theme = { id: 'f', name: 'Forest', mode: 'simple', corners: 'sharp', primaryColor: '#2e7d32', version: 1 };
const NIGHT: Theme = { id: 'n', name: 'Night', mode: 'simple', corners: 'round', primaryColor: '#3300ff', version: 3 };
const LIST: ThemeList = { items: [FOREST], default: { kind: 'organization', themeId: 'f' }, limit: 50, canManage: false };
const MINE: MyThemes = { items: [NIGHT], choice: { kind: 'default' }, limit: 10 };

const root = document.documentElement;

function reset(): void {
  for (const name of ['theme', 'corners', 'customTheme']) delete root.dataset[name];
  root.removeAttribute('style');
}

function create(): { themes: AppThemes; theme: ThemeService; http: HttpTestingController } {
  TestBed.configureTestingModule({ providers: [provideRouter([{ path: '**', children: [] }]), provideApi(), provideHttpClientTesting(), provideI18nTesting()] });
  return { themes: TestBed.inject(AppThemes), theme: TestBed.inject(ThemeService), http: TestBed.inject(HttpTestingController) };
}

async function loaded(list = LIST, mine = MINE) {
  const created = create();
  const done = created.themes.load();
  created.http.expectOne('/api/v1/themes').flush(list);
  created.http.expectOne('/api/v1/me/themes').flush(mine);
  await done;
  return created;
}

describe('AppThemes', () => {
  beforeEach(() => {
    localStorage.clear();
    reset();
  });
  afterEach(() => {
    TestBed.inject(HttpTestingController).verify();
    reset();
  });

  it('writes a choice as an option and back', () => {
    create();
    for (const choice of [{ kind: 'default' }, { kind: 'personal', themeId: 'n' }] as const) {
      expect(choiceOf(optionIdOf(choice))).toEqual(choice);
    }
  });

  it('shows the organization’s default to who chose nothing, and offers every theme', async () => {
    const { theme } = await loaded();
    expect(theme.options().map((o) => o.id)).toEqual(['default', 'standard', 'sharp', 'organization:f', 'personal:n']);
    expect(theme.selected()).toBe('default');
    expect(root.dataset['customTheme']).toBe('f:1');
    expect(root.dataset['corners']).toBe('sharp');
    expect(root.style.getPropertyValue('--mat-sys-primary')).toMatch(/^light-dark/);
  });

  it('starts the next page with the theme shown, before the API answers', async () => {
    await loaded();
    TestBed.resetTestingModule();
    reset();
    const { theme } = create();
    expect(root.dataset['customTheme']).toBe('f:1');
    expect(root.style.getPropertyValue('--mat-sys-primary')).toMatch(/^light-dark/);
    expect(theme.selected()).toBe('organization:f');
    expect(theme.options().at(-1)?.name).toBe('Forest');
  });

  it('applies the theme picked at once and saves the choice', async () => {
    const { themes, http } = await loaded();
    const done = themes.choose('personal:n');
    await vi.waitFor(() => expect(root.dataset['customTheme']).toBe('n:3'));
    expect(root.dataset['corners']).toBeUndefined();
    const request = await vi.waitFor(() => http.expectOne('/api/v1/me/theme-choice'));
    expect(request.request.body).toEqual({ kind: 'personal', themeId: 'n' });
    request.flush({ kind: 'personal', themeId: 'n' });
    await done;
    expect(themes.selected()).toBe('personal:n');
  });

  it('forgets the account’s themes once signed out, for whoever signs in next', async () => {
    const { themes, theme, http } = await loaded(LIST, { ...MINE, choice: { kind: 'personal', themeId: 'n' } });
    expect(root.dataset['customTheme']).toBe('n:3');
    TestBed.inject(AuthService).sessionEnded();
    TestBed.tick();
    expect(themes.mine()).toBeNull();
    expect(root.dataset['customTheme']).toBeUndefined();
    expect(theme.options().some((o) => o.group === 'personal')).toBe(false);
    expect(localStorage.getItem('mlbpp.app-theme')).not.toContain('Night');
    const done = themes.load();
    http.expectOne('/api/v1/themes').flush(LIST);
    http.expectOne('/api/v1/me/themes').flush({ ...MINE, items: [] });
    await done;
    expect(themes.mine()?.items).toEqual([]);
  });

  it('goes back to the theme before when the choice is refused', async () => {
    const { themes, http } = await loaded();
    const done = themes.choose('standard');
    const request = await vi.waitFor(() => http.expectOne('/api/v1/me/theme-choice'));
    expect(root.style.getPropertyValue('--mat-sys-primary')).toBe('');
    request.flush({ code: 'internal' }, { status: 500, statusText: 'Error' });
    await expect(done).rejects.toBeDefined();
    expect(themes.selected()).toBe('default');
    expect(root.dataset['customTheme']).toBe('f:1');
  });

  it('shows the standard theme when the one chosen is gone', async () => {
    await loaded({ ...LIST, items: [], default: { kind: 'standard' } }, { ...MINE, choice: { kind: 'personal', themeId: 'gone' } });
    expect(root.hasAttribute('data-custom-theme')).toBe(false);
  });

  it('asks again after a failure', async () => {
    const { themes, http } = create();
    const failed = themes.load();
    http.expectOne('/api/v1/me/themes').flush(MINE);
    http.expectOne('/api/v1/themes').flush({ code: 'internal' }, { status: 500, statusText: 'Error' });
    await expect(failed).rejects.toBeDefined();
    const done = themes.load();
    http.expectOne('/api/v1/themes').flush(LIST);
    http.expectOne('/api/v1/me/themes').flush(MINE);
    await done;
    expect(themes.organization()?.items).toHaveLength(1);
  });

  it('keeps on this device what is picked before signing in', () => {
    const { theme } = create();
    theme.pick('sharp');
    expect(theme.selected()).toBe('sharp');
    expect(root.dataset['corners']).toBe('sharp');
  });
});
