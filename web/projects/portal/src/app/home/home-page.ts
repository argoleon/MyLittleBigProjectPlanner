import { Component } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';
import { EmptyState } from 'ui';

/** The portal without a portal in its address: each portal has its own, `/portal/<slug>`. */
@Component({
  selector: 'portal-home-page',
  imports: [EmptyState, TranslocoPipe],
  styleUrl: './home-page.scss',
  template: `
    <h1 class="title">{{ 'page.portalHome.title' | transloco }}</h1>
    <ui-empty-state icon="link" [title]="'portalSite.notFound' | transloco" [message]="'page.portalHome.message' | transloco" />
  `,
})
export class HomePage {}
