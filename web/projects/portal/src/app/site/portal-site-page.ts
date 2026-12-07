import { Component, computed, inject, input, resource } from '@angular/core';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, EmptyState, ErrorState, getPortalSite, isApiProblem } from 'ui';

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
 * A portal at `/portal/<slug>` (L13-US01): its name once the API lets the
 * visitor in (a draft opens as a preview for tenant admins); otherwise why
 * not: unknown or unpublished, sign-in required, or no access. Request
 * types and forms come with L13-US02 and US03.
 */
@Component({
  selector: 'portal-site-page',
  imports: [EmptyState, ErrorState, MatProgressBarModule, TranslocoPipe],
  styleUrl: './portal-site-page.scss',
  template: `
    @if (site.isLoading()) {
      <mat-progress-bar mode="indeterminate" [attr.aria-label]="'state.loading' | transloco" />
    } @else if (site.hasValue()) {
      @if (site.value().preview) {
        <p class="preview" role="status">{{ 'portalSite.preview' | transloco }}</p>
      }
      <h1 class="title">{{ site.value().name }}</h1>
      <ui-empty-state icon="support_agent" [title]="'page.portalHome.title' | transloco" [message]="'page.portalHome.message' | transloco" />
    } @else {
      @switch (refusal()) {
        @case ('not_found') {
          <ui-empty-state icon="travel_explore" [headingLevel]="1" [title]="'portalSite.notFound' | transloco" [message]="'portalSite.notFoundHint' | transloco" />
        }
        @case ('sign_in') {
          <ui-empty-state icon="login" [headingLevel]="1" [title]="'errors.portal.sign_in_required' | transloco" [message]="'portalSite.signInHint' | transloco" />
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
  protected readonly site = resource({
    params: () => this.slug(),
    loader: ({ params }) => this.api.invoke(getPortalSite, { slug: params }),
  });
  protected readonly refusal = computed(() => refusalOf(this.site.error()));
}
