import { inject } from '@angular/core';
import { CanActivateFn, Router } from '@angular/router';
import { AuthService, Node, NodeItem, Portal, PortalFields, PortalVisibility } from 'ui';

/** The visibilities, in the order of the mockup's cards. */
export const VISIBILITIES: readonly PortalVisibility[] = ['public', 'authenticated', 'internal', 'invitation_only'];

/** Longest name and slug, as the API checks them. */
export const NAME_MAX = 100;
export const SLUG_MAX = 40;

/** 2 to 40 lower-case letters, digits and single hyphens, a letter or digit at both ends. */
export const SLUG_PATTERN = /^[a-z0-9]+(-[a-z0-9]+)*$/;

/** Requests without an account only make sense on a public portal. */
export function allowsAnonymous(visibility: PortalVisibility): boolean {
  return visibility === 'public';
}

/** External accounts sign themselves up on public and authenticated portals. */
export function allowsSelfSignup(visibility: PortalVisibility): boolean {
  return visibility === 'public' || visibility === 'authenticated';
}

/**
 * A slug suggested from `name`: lower case, accents dropped, other
 * characters turned into single hyphens, cut to the longest slug.
 */
export function slugFromName(name: string): string {
  const words = name
    .normalize('NFKD')
    .replace(/[̀-ͯ]/g, '')
    .replace(/œ/gi, 'oe')
    .replace(/æ/gi, 'ae')
    .toLowerCase()
    .split(/[^a-z0-9]+/)
    .filter((word) => word.length > 0);
  return words.join('-').slice(0, SLUG_MAX).replace(/-+$/, '');
}

/** The settings of the General tab. */
export interface GeneralValue {
  readonly name: string;
  readonly slug: string;
  readonly projectId: string;
  readonly visibility: PortalVisibility;
  readonly anonymousEnabled: boolean;
  readonly selfSignupEnabled: boolean;
  /** Requests a minute to the portal; null: the default. */
  readonly rateLimitPerMinute: number | null;
}

/** Bounds of a portal's own rate limit, as the API checks them. */
export const RATE_LIMIT_MIN = 1;
export const RATE_LIMIT_MAX = 100_000;

export function generalValueOf(portal: Portal): GeneralValue {
  return {
    name: portal.name,
    slug: portal.slug,
    projectId: portal.project.id,
    visibility: portal.visibility,
    anonymousEnabled: portal.anonymousEnabled,
    selfSignupEnabled: portal.selfSignupEnabled,
    rateLimitPerMinute: portal.rateLimitPerMinute ?? null,
  };
}

/** The body to save: names trimmed, the options the visibility does not allow off. */
export function bodyOf(value: GeneralValue): PortalFields {
  return {
    name: value.name.trim(),
    slug: value.slug.trim(),
    projectId: value.projectId,
    visibility: value.visibility,
    anonymousEnabled: value.anonymousEnabled && allowsAnonymous(value.visibility),
    selfSignupEnabled: value.selfSignupEnabled && allowsSelfSignup(value.visibility),
    rateLimitPerMinute: typeof value.rateLimitPerMinute === 'number' ? value.rateLimitPerMinute : null,
  };
}

export function sameValue(a: GeneralValue, b: GeneralValue): boolean {
  const [x, y] = [bodyOf(a), bodyOf(b)];
  return (Object.keys(x) as (keyof PortalFields)[]).every((key) => x[key] === y[key]);
}

/** A project a portal may feed: live, with its key. */
export function isLiveProject(item: NodeItem): item is Node & { key: string } {
  const node = item as Partial<Node>;
  return node.type === 'project' && !!node.key && node.archived === false;
}

/** Portals are the tenant admins' (§3): others go back home. */
export const tenantAdminGuard: CanActivateFn = () =>
  inject(AuthService).session()?.account.tenantRole === 'tenant_admin' ? true : inject(Router).createUrlTree(['/']);
