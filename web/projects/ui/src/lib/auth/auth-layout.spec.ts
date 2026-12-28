import { Component } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { TestbedHarnessEnvironment } from '@angular/cdk/testing/testbed';
import { MatMenuHarness } from '@angular/material/menu/testing';
import { provideRouter } from '@angular/router';

import { LocaleService } from '../i18n/locale.service';
import { AccountMenu } from '../shell/account-menu';
import { axeViolations, landmarkViolations } from '../testing/axe';
import { provideI18nTesting } from '../testing/i18n-testing';
import { AuthLayout } from './auth-layout';

@Component({
  imports: [AuthLayout],
  template: `<ui-auth-layout><h1>Sign in</h1><p>Form</p></ui-auth-layout>`,
})
class Page {}

beforeEach(() => localStorage.clear());

describe('AuthLayout', () => {
  it('frames the page with the product name and the language choice', async () => {
    TestBed.configureTestingModule({ providers: [provideI18nTesting(), provideRouter([])] });
    const fixture = TestBed.createComponent(Page);
    await fixture.whenStable();
    const element = fixture.nativeElement as HTMLElement;

    expect(element.querySelector('.brand-name')?.textContent).toBe('My Little Big Project Planner');
    expect(element.querySelector('main h1')?.textContent).toBe('Sign in');
    const languages = Array.from(element.querySelectorAll<HTMLButtonElement>('nav button'));
    expect(languages.map((b) => b.textContent?.trim())).toEqual(['Français', 'English']);
    expect(languages.map((b) => b.getAttribute('aria-pressed'))).toEqual(['false', 'true']);
    expect(element.querySelector('nav')?.getAttribute('aria-label')).toBe('Language');

    languages[0].click();
    await fixture.whenStable();
    expect(TestBed.inject(LocaleService).language()).toBe('fr');
    expect(languages[0].getAttribute('aria-pressed')).toBe('true');
    expect(await axeViolations(element)).toEqual([]);
  });
});

describe('AccountMenu', () => {
  it('names the member, opens their account and signs out', async () => {
    TestBed.configureTestingModule({ providers: [provideI18nTesting(), provideRouter([])] });
    const fixture = TestBed.createComponent(AccountMenu);
    fixture.componentRef.setInput('displayName', 'Lucas Bernard');
    fixture.componentRef.setInput('email', 'lucas@acme.example');
    let signedOut = 0;
    let security = 0;
    let account = 0;
    fixture.componentInstance.signOut.subscribe(() => signedOut++);
    fixture.componentInstance.security.subscribe(() => security++);
    fixture.componentInstance.account.subscribe(() => account++);
    await fixture.whenStable();

    const menu = await TestbedHarnessEnvironment.loader(fixture).getHarness(MatMenuHarness);
    expect(await (await menu.host()).getAttribute('aria-label')).toBe('Account: Lucas Bernard');
    await menu.open();
    const panel = document.querySelector('.mat-mdc-menu-panel') as HTMLElement;
    expect(panel.textContent).toContain('Lucas Bernard');
    expect(panel.textContent).toContain('lucas@acme.example');
    await menu.clickItem({ text: /My account/ });
    expect(account).toBe(1);
    await menu.open();
    await menu.clickItem({ text: /Two-step verification/ });
    expect(security).toBe(1);
    await menu.open();
    await menu.clickItem({ text: /Sign out/ });
    expect(signedOut).toBe(1);
  });

  // The product name sat outside every landmark (RGAA 12.6, L17-US04).
  it('puts every content in a landmark: the product name in the banner', async () => {
    TestBed.configureTestingModule({ providers: [provideI18nTesting(), provideRouter([])] });
    const fixture = TestBed.createComponent(Page);
    await fixture.whenStable();
    const element = fixture.nativeElement as HTMLElement;

    expect(element.querySelector('header .brand-name')?.textContent).toBe('My Little Big Project Planner');
    expect(await landmarkViolations(element)).toEqual([]);
  });

  it('links to the accessibility statement, and widens its card for a page to read', async () => {
    TestBed.configureTestingModule({ providers: [provideI18nTesting(), provideRouter([])] });
    const fixture = TestBed.createComponent(AuthLayout);
    await fixture.whenStable();
    const element = fixture.nativeElement as HTMLElement;

    const link = element.querySelector('footer a.accessibility');
    expect(link?.textContent).toBe('Accessibility: partially compliant');
    expect(link?.getAttribute('href')).toBe('/accessibility');
    // And to the source code (AGPL-3.0).
    expect(element.querySelector('footer ui-source-link a')).not.toBeNull();
    expect(element.querySelector('main')?.classList).not.toContain('wide');
    fixture.componentRef.setInput('wide', true);
    await fixture.whenStable();
    expect(element.querySelector('main')?.classList).toContain('wide');
  });
});
