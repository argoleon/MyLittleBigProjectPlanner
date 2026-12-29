/**
 * Integration test of the request portal: boots the root component with the
 * portal's routes and providers. Without a portal in the address, a
 * placeholder; with one, its name in the bar, and who is signed in with
 * their menu (My requests, sign out), or a link to sign in. Its appearance
 * (L13-US07): its logo with an alternative text, its brand color theming
 * the whole page, removed on leaving it.
 */
import { HttpTestingController } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { Router } from '@angular/router';
import { LocaleService } from 'ui';
import { axeViolations } from 'ui/testing';

import { SIGNED_OUT, SITE, openPortal } from './testing/portal-harness';

const BRANDED = {
  name: 'IT support',
  brandColor: '#0b6e4f',
  logo: { url: '/api/v1/portal/it-support/logo?v=logo-1', width: 240, height: 64 },
};

/** A portal open, its request types answered. */
async function openSite(site: object) {
  const portal = await openPortal('/it-support');
  await portal.respond('GET', '/api/v1/portal/it-support', site);
  await portal.respond('GET', '/api/v1/portal/it-support/request-types', { items: [] });
  return portal;
}

describe('Portal', () => {
  afterEach(() => {
    TestBed.inject(HttpTestingController).verify();
    document.documentElement.removeAttribute('style');
  });

  it('renders the portal shell and its placeholder without a portal in the address', async () => {
    const { text, element } = await openPortal('/');
    expect(text('header .brand-name')).toBe('Request portal');
    expect(text('main h1')).toBe('Welcome to the portal');
    expect(document.title).toBe('Welcome to the portal · Request portal');
    expect(element.querySelector('header .sign-in, header .account')).toBeNull();
    expect(await axeViolations(element)).toEqual([]);
  });

  // The portal had none (RGAA 12.7, L17-US04).
  it('starts with a skip link moving the focus to the main area, without navigating', async () => {
    const { element } = await openPortal('/');
    const skip = element.querySelector<HTMLAnchorElement>('a.skip-link')!;
    expect(element.querySelector('a')).toBe(skip);
    expect(skip.textContent).toBe('Skip to content');
    skip.click();
    expect(document.activeElement).toBe(element.querySelector('main'));
    expect(TestBed.inject(Router).url).toBe('/');
  });

  // The accessibility statement (L17-US04), linked from every page.
  it('links to the accessibility statement: the portal\'s, or the application\'s without a portal', async () => {
    const home = await openPortal('/');
    expect(home.element.querySelector('main + footer a.accessibility')?.getAttribute('href')).toBe('/accessibility');
    // And to the source code (AGPL-3.0).
    expect(home.element.querySelector('main + footer ui-source-link a')).not.toBeNull();
    TestBed.resetTestingModule();

    const { element, text, router, settle } = await openSite(SIGNED_OUT);
    const link = element.querySelector<HTMLAnchorElement>('main + footer a.accessibility')!;
    expect(link.textContent?.trim()).toBe('Accessibility: partially compliant');
    expect(link.getAttribute('href')).toBe('/it-support/accessibility');
    link.click();
    // The page is loaded lazily: as long as it takes.
    await vi.waitFor(async () => {
      await settle();
      expect(router.url).toBe('/it-support/accessibility');
      expect(text('main h1')).toBe('Accessibility statement');
    });
    expect(text('header .brand-name')).toBe('IT support');
    expect(document.title).toBe('Accessibility statement · Request portal');
    expect(await axeViolations(element)).toEqual([]);
  });

  it('follows the language of the user', async () => {
    const { fixture, text } = await openPortal('/');
    TestBed.inject(LocaleService).use('fr');
    await fixture.whenStable();
    expect(text('main h1')).toBe('Bienvenue sur le portail');
    expect(document.title).toBe('Bienvenue sur le portail · Portail de demandes');
  });

  it('shows the portal and a way to sign in to a visitor without an account', async () => {
    const { text, element } = await openSite(SIGNED_OUT);
    expect(text('header .brand-name')).toBe('IT support');
    expect(element.querySelector('header .brand-name')?.getAttribute('href')).toBe('/it-support');
    expect(element.querySelector('header a.sign-in')?.getAttribute('href')).toBe('/it-support/sign-in?returnUrl=%2Fit-support');
    expect(element.querySelector('header .account')).toBeNull();
    expect(await axeViolations(element)).toEqual([]);
  });

  it('shows the portal\'s logo and themes the page with its brand color, until it leaves the portal', async () => {
    const portal = await openPortal('/it-support', { branding: BRANDED });
    await portal.respond('GET', '/api/v1/portal/it-support', SIGNED_OUT);
    await portal.respond('GET', '/api/v1/portal/it-support/request-types', { items: [] });
    const logo = portal.element.querySelector<HTMLImageElement>('header img.brand-logo')!;
    expect(logo.getAttribute('src')).toBe('/api/v1/portal/it-support/logo?v=logo-1');
    expect(logo.getAttribute('alt')).toBe('Logo of IT support');
    expect([logo.getAttribute('width'), logo.getAttribute('height')]).toEqual(['240', '64']);
    expect(portal.element.querySelector('header .brand-icon')).toBeNull();
    expect(portal.text('header .brand-name')).toBe('IT support');
    const root = document.documentElement.style;
    await vi.waitFor(() => expect(root.getPropertyValue('--mat-sys-primary')).toMatch(/^light-dark\(#[0-9a-f]{6}, #[0-9a-f]{6}\)$/));
    expect(root.getPropertyValue('--mat-sys-surface')).toMatch(/^light-dark\(/);
    expect(await axeViolations(portal.element)).toEqual([]);

    // The portal app's own home: the product's theme again.
    await portal.router.navigateByUrl('/');
    await portal.settle();
    await vi.waitFor(() => expect(root.getPropertyValue('--mat-sys-primary')).toBe(''));
    expect(portal.element.querySelector('header img')).toBeNull();
  });

  it('keeps the product\'s theme and an icon for a portal without brand color nor logo', async () => {
    const portal = await openSite(SIGNED_OUT);
    expect(portal.element.querySelector('header img')).toBeNull();
    expect(portal.element.querySelector('header .brand-icon')).not.toBeNull();
    await portal.settle();
    expect(document.documentElement.style.getPropertyValue('--mat-sys-primary')).toBe('');
  });

  it('gives a requester signed in their requests, and signs them out back to the portal', async () => {
    const { element, fixture, respond, left } = await openSite(SITE);
    expect(element.querySelector('header a.sign-in')).toBeNull();
    const account = element.querySelector<HTMLButtonElement>('header button.account')!;
    expect(account.getAttribute('aria-label')).toBe('Account: Marie Roche');
    account.click();
    await fixture.whenStable();
    const menu = document.querySelector('.mat-mdc-menu-panel')!;
    expect(menu.querySelector('.who')?.textContent?.trim()).toBe('Marie Roche');
    expect(menu.querySelector('a[mat-menu-item]')?.getAttribute('href')).toBe('/it-support/requests');
    menu.querySelector<HTMLButtonElement>('button.sign-out')!.click();
    await respond('POST', '/api/v1/portal/it-support/sign-out', null, 204);
    expect(left).toEqual(['/it-support']);
  });
});
