/**
 * Integration test of the request portal: boots the root component with the
 * portal's routes and providers. Without a portal in the address, a
 * placeholder; with one, its name in the bar, and who is signed in with
 * their menu (My requests, sign out), or a link to sign in.
 */
import { HttpTestingController } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { LocaleService } from 'ui';
import { axeViolations } from 'ui/testing';

import { SIGNED_OUT, SITE, openPortal } from './testing/portal-harness';

/** A portal open, its request types answered. */
async function openSite(site: object) {
  const portal = await openPortal('/it-support');
  await portal.respond('GET', '/api/v1/portal/it-support', site);
  await portal.respond('GET', '/api/v1/portal/it-support/request-types', { items: [] });
  return portal;
}

describe('Portal', () => {
  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('renders the portal shell and its placeholder without a portal in the address', async () => {
    const { text, element } = await openPortal('/');
    expect(text('header .brand-name')).toBe('Request portal');
    expect(text('main h1')).toBe('Welcome to the portal');
    expect(document.title).toBe('Welcome to the portal · Request portal');
    expect(element.querySelector('header .sign-in, header .account')).toBeNull();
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
