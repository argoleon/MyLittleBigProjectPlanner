import { inject } from '@angular/core';
import { CanActivateFn, Router } from '@angular/router';
import { AuthService } from 'ui';

/** The platform is its super admins' (§3): others go back home. */
export const platformAdminGuard: CanActivateFn = () =>
  inject(AuthService).session()?.platformAdmin === true ? true : inject(Router).createUrlTree(['/']);

/** Storage quotas are typed in gigabytes, as sizes are shown (units of 1,000). */
const GIGABYTE = 1_000_000_000;

/** The gigabytes of a quota of `bytes`, as its field shows them; `null`: unlimited. */
export function quotaInGigabytes(bytes: number | null): number | null {
  return bytes === null ? null : bytes / GIGABYTE;
}

/** The bytes of a quota typed as `gigabytes`; an empty field: unlimited. */
export function quotaInBytes(gigabytes: number | null): number | null {
  return gigabytes === null ? null : Math.round(gigabytes * GIGABYTE);
}

/** Longest name and identifier of an organization, and the form of the latter, as the API checks them. */
export const ORGANIZATION_NAME_MAX = 200;
export const ORGANIZATION_SLUG_MAX = 63;
export const ORGANIZATION_SLUG_PATTERN = /^[a-z0-9]([a-z0-9-]*[a-z0-9])?$/;
