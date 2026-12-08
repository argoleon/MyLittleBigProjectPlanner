import { LocationStrategy } from '@angular/common';
import { Injectable, computed, inject, signal } from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { NavigationEnd, Router } from '@angular/router';
import { filter, map } from 'rxjs';
import { PortalSite, StatusCategory, WorkflowCategory } from 'ui';

/** Where the application signs its members in; it sends them back to `returnUrl`. */
export const SIGN_IN_PAGE = '/sign-in';

/**
 * The portal open in the page, once the API let the visitor in: the shell
 * shows its name and who is signed in; its pages read it. Set by the portal
 * page (`PortalSitePage`), cleared when it closes.
 */
@Injectable({ providedIn: 'root' })
export class CurrentPortal {
  private readonly router = inject(Router);
  private readonly location = inject(LocationStrategy);

  readonly site = signal<PortalSite | null>(null);
  /** Whoever is signed in on the portal; null for a visitor without an account. */
  readonly viewer = computed(() => this.site()?.viewer ?? null);

  /** The page shown, as the router knows it (without the portal's base). */
  private readonly url = toSignal(
    this.router.events.pipe(
      filter((event) => event instanceof NavigationEnd),
      map(() => this.router.url),
    ),
    { initialValue: this.router.url },
  );

  /**
   * The portal's sign-in page (L13-US04), coming back to the page shown;
   * members of the organization go on from there to its own sign-in.
   */
  readonly signInHref = computed(() => {
    const url = this.url();
    const slug = url.split(/[/?#]/)[1] ?? '';
    return `${this.location.prepareExternalUrl(`/${slug}/sign-in`)}?returnUrl=${encodeURIComponent(url)}`;
  });

  /** The full address of `path` of the portal (`/<slug>` → `/portal/<slug>`). */
  hrefOf(path: string): string {
    return this.location.prepareExternalUrl(path);
  }
}

/** The chip category of a workflow category of the API. */
export function chipCategory(category: WorkflowCategory): StatusCategory {
  return category === 'in_progress' ? 'progress' : category === 'done' ? 'done' : 'todo';
}
