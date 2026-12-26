import { TestbedHarnessEnvironment } from '@angular/cdk/testing/testbed';
import { Component, signal } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { MatMenuHarness } from '@angular/material/menu/testing';

import { LocaleService } from '../i18n/locale.service';
import { axeViolations } from '../testing/axe';
import { provideI18nTesting } from '../testing/i18n-testing';
import { PRODUCT_THEMES, ThemeService } from '../theming/theme.service';
import { LanguageMenu } from './language-menu';
import { TenantSwitcher } from './tenant-switcher';
import { ThemeMenu } from './theme-menu';

@Component({
  imports: [LanguageMenu, ThemeMenu],
  template: `<ui-language-menu /><ui-theme-menu />`,
})
class Menus {}

async function setUp() {
  localStorage.clear();
  delete document.documentElement.dataset['theme'];
  delete document.documentElement.dataset['corners'];
  TestBed.configureTestingModule({ providers: [provideI18nTesting()] });
  const fixture = TestBed.createComponent(Menus);
  await fixture.whenStable();
  const [language, theme] = await TestbedHarnessEnvironment.loader(fixture).getAllHarnesses(MatMenuHarness);
  return { fixture, language, theme };
}

beforeEach(() => localStorage.clear());

describe('ThemeMenu', () => {
  it('offers the modes and the themes as radio items, and applies those picked', async () => {
    const { fixture, theme } = await setUp();
    const button = await theme.host();
    expect(await button.getAttribute('aria-label')).toBe('Theme: System default, Standard');

    await theme.open();
    const items = await theme.getItems();
    expect(await Promise.all(items.map((i) => i.getText()))).toEqual([
      'brightness_autoSystem default',
      'light_modeLight',
      'dark_modeDark',
      'checkStandard',
      'paletteSharp',
    ]);
    const roles = await Promise.all(items.map(async (i) => (await i.host()).getAttribute('role')));
    expect(roles).toEqual(Array(5).fill('menuitemradio'));
    const checked = await Promise.all(items.map(async (i) => (await i.host()).getAttribute('aria-checked')));
    expect(checked).toEqual(['true', 'false', 'false', 'true', 'false']);

    await items[2].click();
    await fixture.whenStable();
    expect(document.documentElement.dataset['theme']).toBe('dark');
    expect(await button.getAttribute('aria-label')).toBe('Theme: Dark, Standard');
    expect(await button.text()).toBe('dark_mode');

    await theme.clickItem({ text: /Sharp/ });
    expect(document.documentElement.dataset['theme']).toBe('dark');
    expect(document.documentElement.dataset['corners']).toBe('sharp');
    expect(await button.getAttribute('aria-label')).toBe('Theme: Dark, Sharp');

    await theme.clickItem({ text: /modeLight/ });
    expect(document.documentElement.dataset['theme']).toBe('light');
    expect(document.documentElement.dataset['corners']).toBe('sharp');
    await theme.clickItem({ text: /Standard/ });
    expect(document.documentElement.hasAttribute('data-corners')).toBe(false);
  });

  it('groups the themes of the organization and one’s own, by name', async () => {
    const { fixture, theme } = await setUp();
    TestBed.inject(ThemeService).manage({
      options: signal([
        ...PRODUCT_THEMES,
        { id: 'organization:1', group: 'organization', name: 'Forest' },
        { id: 'personal:2', group: 'personal', name: 'Night' },
      ]),
      selected: signal('personal:2'),
      pick: () => undefined,
    });
    await fixture.whenStable();
    expect(await (await theme.host()).getAttribute('aria-label')).toBe('Theme: System default, Night');
    await theme.open();
    const groups = [...document.querySelectorAll('.mat-mdc-menu-panel [role="group"]')];
    expect(groups.map((group) => group.getAttribute('aria-label'))).toEqual(['Mode', 'Theme', 'Organization themes', 'My themes']);
    expect(groups[3].querySelector('[aria-checked="true"]')?.textContent).toContain('Night');
  });
});

describe('LanguageMenu', () => {
  it('lists each language in its own language and marks the current one', async () => {
    const { language } = await setUp();
    await language.open();
    const items = await language.getItems();
    expect(await Promise.all(items.map((i) => i.getText()))).toEqual(['Français', 'checkEnglish']);
    expect(await (await items[0].host()).getAttribute('lang')).toBe('fr');
    expect(await (await items[1].host()).getAttribute('aria-checked')).toBe('true');

    await items[0].click();
    expect(TestBed.inject(LocaleService).language()).toBe('fr');
  });
});

describe('TenantSwitcher', () => {
  it('shows the current tenant', async () => {
    TestBed.configureTestingModule({ providers: [provideI18nTesting()] });
    const fixture = TestBed.createComponent(TenantSwitcher);
    fixture.componentRef.setInput('tenants', [{ id: 't1', name: 'Acme' }]);
    await fixture.whenStable();
    const element = fixture.nativeElement as HTMLElement;
    expect(element.querySelector('mat-label')?.textContent).toBe('Organization');
    expect(element.querySelector('.mat-mdc-select-value')?.textContent?.trim()).toBe('Acme');
    expect(element.querySelector('mat-select')?.getAttribute('aria-disabled')).toBe('false');
  });

  it('is disabled while no tenant is known', async () => {
    TestBed.configureTestingModule({ providers: [provideI18nTesting()] });
    const fixture = TestBed.createComponent(TenantSwitcher);
    await fixture.whenStable();
    expect((fixture.nativeElement as HTMLElement).querySelector('mat-select')?.getAttribute('aria-disabled')).toBe('true');
  });

  it('lets the user pick another tenant when there are several', async () => {
    TestBed.configureTestingModule({ providers: [provideI18nTesting()] });
    const fixture = TestBed.createComponent(TenantSwitcher);
    fixture.componentRef.setInput('tenants', [
      { id: 't1', name: 'Acme' },
      { id: 't2', name: 'Globex' },
    ]);
    fixture.componentRef.setInput('current', 't2');
    const picked: string[] = [];
    fixture.componentInstance.switched.subscribe((id) => picked.push(id));
    await fixture.whenStable();

    const element = fixture.nativeElement as HTMLElement;
    expect(element.querySelector('.mat-mdc-select-value')?.textContent?.trim()).toBe('Globex');
    expect(element.querySelector('mat-select')?.getAttribute('aria-disabled')).toBe('false');
    const { MatSelectHarness } = await import('@angular/material/select/testing');
    const select = await TestbedHarnessEnvironment.loader(fixture).getHarness(MatSelectHarness);
    await select.clickOptions({ text: 'Acme' });
    expect(picked).toEqual(['t1']);
    // The current tenant stays selected until the page is left.
    expect(await select.getValueText()).toBe('Globex');

    // Picking the current one again switches nothing.
    await select.clickOptions({ text: 'Globex' });
    expect(picked).toEqual(['t1']);
  });

  // An arrow key on the closed list switched the tenant, leaving the page
  // (RGAA 7.4, WCAG 3.2.2, L17-US04).
  it('opens the list on an arrow key instead of switching', async () => {
    TestBed.configureTestingModule({ providers: [provideI18nTesting()] });
    const fixture = TestBed.createComponent(TenantSwitcher);
    fixture.componentRef.setInput('tenants', [
      { id: 't1', name: 'Acme' },
      { id: 't2', name: 'Globex' },
    ]);
    const picked: string[] = [];
    fixture.componentInstance.switched.subscribe((id) => picked.push(id));
    await fixture.whenStable();
    const { MatSelectHarness } = await import('@angular/material/select/testing');
    const select = await TestbedHarnessEnvironment.loader(fixture).getHarness(MatSelectHarness);

    await (await select.host()).dispatchEvent('keydown', { key: 'ArrowDown', keyCode: 40 });
    expect(picked).toEqual([]);
    expect(await select.getValueText()).toBe('Acme');
    expect(await select.isOpen()).toBe(true);

    // Chosen in the list, it switches.
    await select.clickOptions({ text: 'Globex' });
    expect(picked).toEqual(['t2']);
  });

  it('shows a second line under each tenant, such as the role there', async () => {
    TestBed.configureTestingModule({ providers: [provideI18nTesting()] });
    const fixture = TestBed.createComponent(TenantSwitcher);
    fixture.componentRef.setInput('tenants', [
      { id: 't1', name: 'Acme', detailKey: 'shell.role.member' },
      { id: 't2', name: 'Globex', detailKey: 'shell.role.tenant_admin' },
    ]);
    await fixture.whenStable();
    const { MatSelectHarness } = await import('@angular/material/select/testing');
    const select = await TestbedHarnessEnvironment.loader(fixture).getHarness(MatSelectHarness);
    // The field shows the name alone.
    expect(await select.getValueText()).toBe('Acme');
    await select.open();
    const details = Array.from(document.querySelectorAll('mat-option .detail')).map((e) => e.textContent);
    expect(details).toEqual(['Member', 'Organization admin']);
    expect(await axeViolations(document.querySelector('.cdk-overlay-container') as HTMLElement)).toEqual([]);
  });
});
