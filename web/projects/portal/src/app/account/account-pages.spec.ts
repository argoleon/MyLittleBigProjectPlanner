/**
 * Tests of the account pages of a portal (L13-US04), the API mocked at the
 * HTTP level and the real translations: the return path kept within the
 * portal; signing in with a password or an emailed link, and the members of
 * the organization sent to its own sign-in; signing up; accepting an
 * invitation or finishing a sign-up, with a new or an existing account;
 * links refused; the forgotten password; accessibility.
 */
import { HttpTestingController } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { FormBuilder } from '@angular/forms';
import { axeViolations } from 'ui/testing';

import { openPortal, problem } from '../testing/portal-harness';
import { returnPath, sameAsPassword } from './account';

const API = '/api/v1/portal/it-support';
const ENTRANCE = { name: 'IT support', selfSignupEnabled: true };
const PREVIEW = {
  email: 'ana@client.example',
  portalName: 'IT support',
  invitedBy: 'Alice Admin',
  newAccount: true,
  organizationSignIn: false,
  expiresAt: '2026-12-15T09:00:00Z',
};

type Page = Awaited<ReturnType<typeof openPortal>>;

function kit(portal: Page) {
  const { element, settle } = portal;
  const field = (name: string) => element.querySelector<HTMLInputElement>(`main input[formcontrolname="${name}"]`);
  const type = async (name: string, value: string) => {
    const input = field(name)!;
    input.value = value;
    input.dispatchEvent(new Event('input'));
    await settle();
  };
  const click = async (selector: string) => {
    const target = element.querySelector<HTMLElement>(selector);
    if (!target) throw new Error(`nothing to click at ${selector}`);
    target.click();
    await settle();
  };
  const errors = () => Array.from(element.querySelectorAll('main mat-error')).map((e) => e.textContent?.trim());
  return { field, type, click, errors };
}

describe('account rules', () => {
  it('comes back only to a page of the same portal', () => {
    expect(returnPath('it-support', '/it-support/requests/SUP-9')).toBe('/it-support/requests/SUP-9');
    expect(returnPath('it-support', '/it-support?tab=1')).toBe('/it-support?tab=1');
    expect(returnPath('it-support', '/it-support')).toBe('/it-support');
    expect(returnPath('it-support', undefined)).toBe('/it-support');
    expect(returnPath('it-support', '/suppliers/requests')).toBe('/it-support');
    expect(returnPath('it-support', '/it-supportx')).toBe('/it-support');
    expect(returnPath('it-support', '//evil.example/it-support')).toBe('/it-support');
    expect(returnPath('it-support', '/it-support/..//evil.example')).toBe('/it-support');
    expect(returnPath('it-support', '/it-support/\\evil.example')).toBe('/it-support');
    expect(returnPath('it-support', 'https://evil.example/it-support')).toBe('/it-support');
  });

  it('wants the confirmation to repeat the password', () => {
    const form = new FormBuilder().nonNullable.group({ password: ['secret'], confirmation: ['', sameAsPassword] });
    expect(form.controls.confirmation.hasError('mismatch')).toBe(true);
    form.controls.confirmation.setValue('secret');
    expect(form.controls.confirmation.valid).toBe(true);
  });
});

describe('SignInPage', () => {
  afterEach(() => TestBed.inject(HttpTestingController).verify());

  async function openSignIn(returnUrl = '%2Fit-support%2Frequests') {
    const portal = await openPortal(`/it-support/sign-in?returnUrl=${returnUrl}`);
    return { ...portal, ...kit(portal) };
  }

  it('signs in with a password and goes back to the page asked for', async () => {
    const { respond, text, element, type, click, errors, left } = await openSignIn();
    await respond('GET', `${API}/entrance`, ENTRANCE);
    expect(text('main h1')).toBe('Sign in to IT support');
    expect(document.title).toBe('Sign in · Request portal');
    expect(element.querySelector('main a.sign-up')?.getAttribute('href')).toBe('/it-support/sign-up');
    expect(element.querySelector('main a.organization')?.getAttribute('href')).toBe('/sign-in?returnUrl=%2Fit-support%2Frequests');
    expect(await axeViolations(element)).toEqual([]);

    await click('main form button[type="submit"]');
    expect(errors()).toEqual(['This field is required.', 'This field is required.']);

    await type('email', ' ana@client.example ');
    await type('password', 'a long passphrase');
    await click('main form button[type="submit"]');
    const signedIn = await respond('POST', `${API}/sign-in`, { signedIn: true, organizationSignIn: false });
    expect(signedIn.request.body).toEqual({ email: 'ana@client.example', password: 'a long passphrase' });
    expect(left).toEqual(['/it-support/requests']);
  });

  it('sends a member of the organization to its own sign-in, and shows a wrong password', async () => {
    const { respond, text, element, type, click, left } = await openSignIn('https%3A%2F%2Fevil.example');
    await respond('GET', `${API}/entrance`, { ...ENTRANCE, selfSignupEnabled: false });
    expect(element.querySelector('main a.sign-up')).toBeNull();
    await type('email', 'marie@corp.example');
    await type('password', 'a long passphrase');
    await click('main form button[type="submit"]');
    await respond('POST', `${API}/sign-in`, problem(403, 'portal.organization_sign_in'), 403);
    expect(text('main [role="alert"]')).toContain('This is an account of the organization');
    expect(element.querySelector('main [role="alert"] a')?.getAttribute('href')).toBe('/sign-in?returnUrl=%2Fit-support');

    await click('main form button[type="submit"]');
    await respond('POST', `${API}/sign-in`, problem(401, 'auth.invalid_credentials'), 401);
    expect(element.querySelector('main [role="alert"] a')).toBeNull();
    expect(left).toEqual([]);
  });

  it('asks for the verification code of an account that has one', async () => {
    const { respond, text, element, type, click, left } = await openSignIn();
    await respond('GET', `${API}/entrance`, ENTRANCE);
    await type('email', 'ana@client.example');
    await type('password', 'a long passphrase');
    expect(element.querySelector('main input[formcontrolname="code"]')).toBeNull();
    await click('main form button[type="submit"]');
    await respond('POST', `${API}/sign-in`, problem(401, 'auth.code_required'), 401);
    expect(text('main [role="alert"]')).toBe('This account also needs a verification code.');
    expect(await axeViolations(element)).toEqual([]);
    await type('code', ' 482913 ');
    await click('main form button[type="submit"]');
    const signedIn = await respond('POST', `${API}/sign-in`, { signedIn: true, organizationSignIn: false });
    expect(signedIn.request.body).toEqual({ email: 'ana@client.example', password: 'a long passphrase', code: '482913' });
    expect(left).toEqual(['/it-support/requests']);
  });

  it('emails a sign-in link to the address typed', async () => {
    const { respond, text, type, click, errors, http } = await openSignIn();
    await respond('GET', `${API}/entrance`, ENTRANCE);
    await click('main button.magic-link');
    expect(errors()).toEqual(['This field is required.']);
    expect(http.match(() => true)).toEqual([]);
    await type('email', 'ana@client.example');
    await click('main button.magic-link');
    const sent = await respond('POST', `${API}/magic-link`, null, 202);
    expect(sent.request.body).toEqual({ email: 'ana@client.example' });
    expect(text('main [role="status"]')).toBe('If ana@client.example has an account for this portal, a sign-in link is on its way. It works for 15 minutes.');
  });

  it('shows a portal that does not exist', async () => {
    const { respond, text } = await openSignIn();
    await respond('GET', `${API}/entrance`, problem(404, 'not_found'), 404);
    expect(text('main [role="heading"]')).toBe('Portal not found');
  });
});

describe('SignUpPage', () => {
  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('sends the link that proves the email', async () => {
    const portal = await openPortal('/it-support/sign-up');
    const { respond, text, element } = portal;
    const { type, click } = kit(portal);
    await respond('GET', `${API}/entrance`, ENTRANCE);
    expect(text('main h1')).toBe('Create your account for IT support');
    expect(await axeViolations(element)).toEqual([]);
    await type('email', 'ana@client.example');
    await click('main form button[type="submit"]');
    const sent = await respond('POST', `${API}/sign-up`, null, 202);
    expect(sent.request.body).toEqual({ email: 'ana@client.example' });
    expect(text('main [role="status"]')).toContain('A link is on its way to ana@client.example');
  });

  it('says when the portal takes no sign-ups', async () => {
    const { respond, text, element } = await openPortal('/it-support/sign-up');
    await respond('GET', `${API}/entrance`, { ...ENTRANCE, selfSignupEnabled: false });
    expect(text('main [role="alert"]')).toBe('This portal does not take sign-ups: ask its team for an invitation.');
    expect(element.querySelector('main form')).toBeNull();
  });
});

describe('JoinPage', () => {
  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('accepts an invitation with a new account, then lands on the portal signed in', async () => {
    const portal = await openPortal('/it-support/accept-invitation?token=tok1');
    const { respond, text, element, left } = portal;
    const { type, click, errors } = kit(portal);
    const previewed = await respond('POST', `${API}/invitation`, PREVIEW);
    expect(previewed.request.body).toEqual({ token: 'tok1' });
    expect(text('main h1')).toBe('Join the portal');
    expect(text('main .subtitle')).toBe('Alice Admin invites you to the IT support portal, to submit and follow your requests.');
    expect(await axeViolations(element)).toEqual([]);

    await type('displayName', 'Ana Client');
    await type('password', 'too short');
    await type('confirmation', 'something else');
    await click('main form button[type="submit"]');
    expect(errors()).toEqual(['This is too short.', 'The two passwords differ.']);

    await type('password', 'a long passphrase');
    await type('confirmation', 'a long passphrase');
    await click('main form button[type="submit"]');
    const accepted = await respond('POST', `${API}/invitation/accept`, { signedIn: true, organizationSignIn: false });
    expect(accepted.request.body).toEqual({ token: 'tok1', displayName: 'Ana Client', password: 'a long passphrase' });
    expect(left).toEqual(['/it-support']);
  });

  it('lets a member of the organization accept, then sends it to the organization sign-in', async () => {
    const portal = await openPortal('/it-support/accept-invitation?token=tok2');
    const { respond, text, element, left } = portal;
    const { click } = kit(portal);
    await respond('POST', `${API}/invitation`, { ...PREVIEW, newAccount: false, organizationSignIn: true, invitedBy: null });
    expect(text('main .subtitle')).toBe('You are invited to the IT support portal, to submit and follow your requests.');
    expect(element.querySelector('main input[type="password"]')).toBeNull();
    expect(text('main .hint')).toBe('This email is an account of the organization: you will sign in with it.');
    await click('main form button[type="submit"]');
    const accepted = await respond('POST', `${API}/invitation/accept`, { signedIn: false, organizationSignIn: true });
    expect(accepted.request.body).toEqual({ token: 'tok2' });
    expect(text('main [role="status"]')).toBe('Done: your organization account now opens IT support. Sign in with it.');
    expect(element.querySelector('main a[href^="/sign-in"]')?.getAttribute('href')).toBe('/sign-in?returnUrl=%2Fit-support');
    expect(left).toEqual([]);
  });

  it('finishes a sign-up with an existing account', async () => {
    const portal = await openPortal('/it-support/verify-email?token=tok3');
    const { respond, text, left } = portal;
    const { click } = kit(portal);
    await respond('POST', `${API}/sign-up/verification`, { ...PREVIEW, newAccount: false, invitedBy: null });
    expect(text('main h1')).toBe('Finish creating your account');
    expect(text('main .hint')).toBe('You already have an account with this email: your password stays the same.');
    await click('main form button[type="submit"]');
    const completed = await respond('POST', `${API}/sign-up/complete`, { signedIn: true, organizationSignIn: false });
    expect(completed.request.body).toEqual({ token: 'tok3' });
    expect(left).toEqual(['/it-support']);
  });

  it('refuses a link that expired or was used, and a page opened without one', async () => {
    const used = await openPortal('/it-support/verify-email?token=old');
    await used.respond('POST', `${API}/sign-up/verification`, problem(400, 'portal.link_invalid'), 400);
    expect(used.text('main [role="alert"]')).toBe('This link is invalid, expired or already used.');
    expect(used.element.querySelector('main a[href="/it-support/sign-up"]')).not.toBeNull();
    expect(used.element.querySelector('main form')).toBeNull();
    TestBed.inject(HttpTestingController).verify();
    TestBed.resetTestingModule();

    const none = await openPortal('/it-support/accept-invitation');
    expect(none.text('main [role="alert"]')).toBe('This page opens from the link of an email.');
  });
});

describe('MagicLinkPage', () => {
  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('signs in only once the button is pressed (mail scanners open links)', async () => {
    const portal = await openPortal('/it-support/magic-link?token=tok4');
    const { respond, http, left, element } = portal;
    const { click } = kit(portal);
    expect(http.match(() => true)).toEqual([]);
    expect(await axeViolations(element)).toEqual([]);
    await click('main button.submit');
    const used = await respond('POST', `${API}/magic-link/sign-in`, { signedIn: true, organizationSignIn: false });
    expect(used.request.body).toEqual({ token: 'tok4' });
    expect(left).toEqual(['/it-support']);
  });

  it('offers a new link when this one is refused', async () => {
    const portal = await openPortal('/it-support/magic-link?token=old');
    const { respond, text, element } = portal;
    const { click } = kit(portal);
    await click('main button.submit');
    await respond('POST', `${API}/magic-link/sign-in`, problem(400, 'portal.link_invalid'), 400);
    expect(text('main [role="alert"]')).toBe('This link is invalid, expired or already used.');
    expect(element.querySelector('main a[href="/it-support/sign-in"]')).not.toBeNull();
  });
});

describe('password pages', () => {
  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('emails a link to choose a new password', async () => {
    const portal = await openPortal('/it-support/forgot-password');
    const { respond, text, element } = portal;
    const { type, click } = kit(portal);
    expect(await axeViolations(element)).toEqual([]);
    await type('email', 'ana@client.example');
    await click('main form button[type="submit"]');
    const sent = await respond('POST', `${API}/password-reset`, null, 202);
    expect(sent.request.body).toEqual({ email: 'ana@client.example' });
    expect(text('main [role="status"]')).toContain('If ana@client.example has an account for this portal');
  });

  it('chooses a new password, and offers a new link when the token is refused', async () => {
    const portal = await openPortal('/it-support/reset-password?token=tok5');
    const { respond, text, element } = portal;
    const { type, click } = kit(portal);
    await type('password', 'a long passphrase');
    await type('confirmation', 'a long passphrase');
    await click('main form button[type="submit"]');
    await respond('POST', '/api/v1/auth/password-reset/confirm', problem(400, 'auth.reset_token_invalid'), 400);
    expect(element.querySelector('main [role="alert"] a')?.getAttribute('href')).toBe('/it-support/forgot-password');

    await click('main form button[type="submit"]');
    const confirmed = await respond('POST', '/api/v1/auth/password-reset/confirm', null, 204);
    expect(confirmed.request.body).toEqual({ token: 'tok5', password: 'a long passphrase' });
    expect(text('main [role="status"]')).toBe('Your password has been changed. Sign in with the new one.');
    expect(element.querySelector('main a[href="/it-support/sign-in"]')).not.toBeNull();
  });
});
