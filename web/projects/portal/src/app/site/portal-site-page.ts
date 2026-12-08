import { Component, DestroyRef, computed, effect, inject, input, resource } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { RouterOutlet } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, EmptyState, ErrorState, getPortalSite, isApiProblem } from 'ui';

import { CurrentPortal } from '../current-portal';

/** Why a portal does not open, when the API says so. */
type Refusal = 'not_found' | 'sign_in' | 'denied';

/** The refusal `error` stands for; null for any other failure (network, server). */
export function refusalOf(error: unknown): Refusal | null {
  if (!isApiProblem(error)) return null;
  if (error.status === 404) return 'not_found';
  if (error.code === 'portal.sign_in_required') return 'sign_in';
  if (error.code === 'portal.access_denied') return 'denied';
  return null;
}

/**
 * A portal at `/portal/<slug>` (L13-US01): once the API lets the visitor
 * in (a draft opens as a preview for tenant admins), its pages (home,
 * request form, My requests, a request; L13-US03); otherwise why not:
 * unknown or unpublished, sign-in required, or no access.
 */
@Component({
  selector: 'portal-site-page',
  imports: [EmptyState, ErrorState, MatButtonModule, MatProgressBarModule, RouterOutlet, TranslocoPipe],
  styleUrl: './portal-site-page.scss',
  template: `
    @if (site.isLoading() && !site.hasValue()) {
      <mat-progress-bar mode="indeterminate" [attr.aria-label]="'state.loading' | transloco" />
    } @else if (site.hasValue()) {
      @if (site.value().preview) {
        <p class="preview" role="status">{{ 'portalSite.preview' | transloco }}</p>
      }
      <router-outlet />
    } @else {
      @switch (refusal()) {
        @case ('not_found') {
          <ui-empty-state icon="travel_explore" [headingLevel]="1" [title]="'portalSite.notFound' | transloco" [message]="'portalSite.notFoundHint' | transloco" />
        }
        @case ('sign_in') {
          <ui-empty-state icon="login" [headingLevel]="1" [title]="'errors.portal.sign_in_required' | transloco" [message]="'portalSite.signInHint' | transloco">
            <a matButton="filled" class="sign-in" [href]="portal.signInHref()">{{ 'portalSite.signIn' | transloco }}</a>
          </ui-empty-state>
        }
        @case ('denied') {
          <ui-empty-state icon="block" [headingLevel]="1" [title]="'errors.portal.access_denied' | transloco" [message]="'portalSite.deniedHint' | transloco" />
        }
        @default {
          <ui-error-state [error]="site.error()" [headingLevel]="1" (retry)="site.reload()" />
        }
      }
    }
  `,
})
export class PortalSitePage {
  /** Slug of the portal, from the route. */
  readonly slug = input.required<string>();

  private readonly api = inject(Api);
  protected readonly portal = inject(CurrentPortal);
  protected readonly site = resource({
    params: () => this.slug(),
    loader: ({ params }) => this.api.invoke(getPortalSite, { slug: params }),
  });
  protected readonly refusal = computed(() => refusalOf(this.site.error()));

  constructor() {
    effect(() => this.portal.site.set(this.site.hasValue() ? this.site.value() : null));
    inject(DestroyRef).onDestroy(() => this.portal.site.set(null));
  }
}
