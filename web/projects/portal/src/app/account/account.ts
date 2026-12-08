import { LocationStrategy } from '@angular/common';
import { inject } from '@angular/core';
import { AbstractControl, ValidationErrors } from '@angular/forms';
import { LEAVE_APPLICATION, errorTranslationKey, isApiProblem } from 'ui';

import { SIGN_IN_PAGE } from '../current-portal';

/** Shortest password the API accepts (domain rule `PASSWORD_MIN_CHARS`). */
export const PASSWORD_MIN_LENGTH = 12;

/** The confirmation must repeat the password. */
export function sameAsPassword(control: AbstractControl): ValidationErrors | null {
  const password = control.parent?.get('password')?.value as string | undefined;
  return control.value === password ? null : { mismatch: true };
}

/**
 * The page of the portal `slug` to come back to after signing in: `url`
 * when it is a page of this portal (`/<slug>…`), else the portal's home.
 * Never another portal or another site.
 */
export function returnPath(slug: string, url: string | null | undefined): string {
  const home = `/${slug}`;
  if (!url || url.includes('\\') || url.includes('//')) return home;
  return url === home || url.startsWith(`${home}/`) || url.startsWith(`${home}?`) ? url : home;
}

/** Translation key of `error`: its code's, or the generic one. */
export function keyOf(error: unknown): string {
  return isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown');
}

/** The API refused the link itself: unknown, expired or used. */
export function linkRefused(error: unknown): boolean {
  return isApiProblem(error) && error.code === 'portal.link_invalid';
}

/**
 * Leaving the portal's account pages: back to a page of the portal with a
 * full load (the new session takes effect), or to the organization's own
 * sign-in page, which applies its policy and comes back here.
 */
export function portalExits() {
  const location = inject(LocationStrategy);
  const leave = inject(LEAVE_APPLICATION);
  return {
    /** Opens `path` of the portal app (`/<slug>/…`) from scratch. */
    open: (path: string) => leave(location.prepareExternalUrl(path)),
    /** The organization's sign-in page, coming back to `path` of the portal. */
    organizationSignInHref: (path: string) =>
      `${SIGN_IN_PAGE}?returnUrl=${encodeURIComponent(location.prepareExternalUrl(path))}`,
  };
}
