import { Component, computed, inject, input, resource } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, EmptyState, ErrorState, LocaleService, listPortalRequestTypes, IconPipe } from 'ui';

import { CurrentPortal, translated } from '../current-portal';

/**
 * Home of a portal (L13-US03, mockup 06): its welcome headline (L13-US07;
 * else its name), its request types, in the visitor's language, each
 * opening its form; beside them, My requests for whoever is signed in, or
 * a way to sign in.
 */
@Component({
  selector: 'portal-home',
  imports: [IconPipe, EmptyState, ErrorState, MatButtonModule, MatIconModule, MatProgressBarModule, RouterLink, TranslocoPipe],
  styleUrl: './portal-home.scss',
  template: `
    <h1 class="title">{{ headline() }}</h1>
    <p class="intro">{{ 'portalSite.intro' | transloco }}</p>
    <div class="layout">
      <section aria-labelledby="request-types-title">
        <h2 id="request-types-title" class="subtitle">{{ 'portalSite.requestTypes' | transloco }}</h2>
        @if (requestTypes.isLoading() && !requestTypes.hasValue()) {
          <mat-progress-bar mode="indeterminate" [attr.aria-label]="'state.loading' | transloco" />
        } @else if (requestTypes.error()) {
          <ui-error-state [error]="requestTypes.error()" [headingLevel]="3" (retry)="requestTypes.reload()" />
        } @else if (requestTypes.hasValue() && requestTypes.value().items.length > 0) {
          <ul class="request-types">
            @for (requestType of requestTypes.value().items; track requestType.id) {
              <li>
                <a class="request-type" [routerLink]="['new', requestType.id]">
                  <mat-icon class="request-type-icon" aria-hidden="true">{{ requestType.icon | uiIcon }}</mat-icon>
                  <span class="request-type-name">{{ requestType.name }}</span>
                  @if (requestType.description) {
                    <span class="request-type-description">{{ requestType.description }}</span>
                  }
                </a>
              </li>
            }
          </ul>
        } @else {
          <ui-empty-state icon="support_agent" [headingLevel]="3" [title]="'portalSite.noRequestTypesTitle' | transloco" [message]="'portalSite.noRequestTypes' | transloco" />
        }
      </section>
      <aside class="side" aria-labelledby="side-title">
        @if (portal.viewer(); as viewer) {
          <h2 id="side-title">{{ 'portalRequests.title' | transloco }}</h2>
          <p>{{ 'portalSite.myRequestsHint' | transloco: { name: viewer.name } }}</p>
          <a matButton="tonal" routerLink="requests">{{ 'portalSite.openMyRequests' | transloco }}</a>
        } @else {
          <h2 id="side-title">{{ 'portalSite.haveAccount' | transloco }}</h2>
          <p>{{ 'portalSite.haveAccountHint' | transloco }}</p>
          <a matButton="tonal" [href]="portal.signInHref()">{{ 'portalSite.signIn' | transloco }}</a>
        }
      </aside>
    </div>
  `,
})
export class PortalHome {
  /** Slug of the portal, from the parent route. */
  readonly slug = input.required<string>();

  private readonly api = inject(Api);
  protected readonly portal = inject(CurrentPortal);
  private readonly language = inject(LocaleService).language;
  /** The portal's welcome headline in the visitor's language, else its name. */
  protected readonly headline = computed(() => {
    const site = this.portal.site();
    return translated(site?.welcomeTranslations, this.language()) ?? site?.name ?? '';
  });
  /** In the language the visitor reads the portal in. */
  protected readonly requestTypes = resource({
    params: () => ({ slug: this.slug(), language: this.language() }),
    loader: ({ params }) => this.api.invoke(listPortalRequestTypes, { slug: params.slug, 'Accept-Language': params.language }),
  });
}
