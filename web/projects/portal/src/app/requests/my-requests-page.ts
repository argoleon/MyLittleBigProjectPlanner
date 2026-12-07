import { Component, inject, input, linkedSignal, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatTableModule } from '@angular/material/table';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  EmptyState,
  ErrorState,
  InstantPipe,
  LocaleService,
  PortalRequestPage,
  PortalRequestSummary,
  StatusChip,
  errorTranslationKey,
  isApiProblem,
  listPortalRequests,
} from 'ui';

import { CurrentPortal, chipCategory } from '../current-portal';

/** Requests listed per page. */
const PAGE_SIZE = 50;

/**
 * My requests (L13-US03): every ticket the requester reported in the
 * portal's project, newest first, with the status a requester may see.
 */
@Component({
  selector: 'portal-my-requests-page',
  imports: [EmptyState, ErrorState, InstantPipe, MatButtonModule, MatIconModule, MatProgressBarModule, MatTableModule, RouterLink, StatusChip, TranslocoPipe],
  styleUrl: './my-requests-page.scss',
  template: `
    <div class="heading">
      <h1 class="title">{{ 'portalRequests.title' | transloco }}</h1>
      <a matButton="filled" routerLink="..">
        <mat-icon aria-hidden="true">add</mat-icon>
        {{ 'portalRequests.new' | transloco }}
      </a>
    </div>

    @if (!portal.viewer()) {
      <ui-empty-state icon="login" [headingLevel]="2" [title]="'portalRequests.signIn' | transloco" [message]="'portalSite.haveAccountHint' | transloco">
        <a matButton="filled" [href]="portal.signInHref()">{{ 'portalSite.signIn' | transloco }}</a>
      </ui-empty-state>
    } @else if (page.error()) {
      <ui-error-state [error]="page.error()" [headingLevel]="2" (retry)="page.reload()" />
    } @else if (!page.hasValue()) {
      <mat-progress-bar mode="indeterminate" [attr.aria-label]="'state.loading' | transloco" />
    } @else if (list().items.length === 0) {
      <ui-empty-state icon="inbox" [headingLevel]="2" [title]="'portalRequests.empty' | transloco" [message]="'portalRequests.emptyHint' | transloco" />
    } @else {
      <div class="table-scroll">
        <table mat-table [dataSource]="list().items" class="requests">
          <caption class="cdk-visually-hidden">{{ 'portalRequests.title' | transloco }}</caption>
          <ng-container matColumnDef="key">
            <th mat-header-cell *matHeaderCellDef scope="col">{{ 'portalRequests.key' | transloco }}</th>
            <td mat-cell *matCellDef="let request">
              <a class="request-key" [routerLink]="request.key">{{ request.key }}</a>
            </td>
          </ng-container>
          <ng-container matColumnDef="summary">
            <th mat-header-cell *matHeaderCellDef scope="col">{{ 'portalRequests.summary' | transloco }}</th>
            <td mat-cell *matCellDef="let request" class="summary">{{ request.summary }}</td>
          </ng-container>
          <ng-container matColumnDef="status">
            <th mat-header-cell *matHeaderCellDef scope="col">{{ 'portalRequests.status' | transloco }}</th>
            <td mat-cell *matCellDef="let request">
              <ui-status-chip [category]="category(request)" [label]="request.status.label" />
            </td>
          </ng-container>
          <ng-container matColumnDef="updatedAt">
            <th mat-header-cell *matHeaderCellDef scope="col">{{ 'portalRequests.updatedAt' | transloco }}</th>
            <td mat-cell *matCellDef="let request" class="date">{{ request.updatedAt | instant: { dateStyle: 'medium', timeStyle: 'short' } }}</td>
          </ng-container>
          <tr mat-header-row *matHeaderRowDef="columns"></tr>
          <tr mat-row *matRowDef="let row; columns: columns"></tr>
        </table>
      </div>
      @if (moreErrorKey(); as key) {
        <p class="load-error" role="alert">{{ key | transloco }}</p>
      }
      @if (list().cursor) {
        <button matButton="outlined" type="button" class="more" [disabled]="loadingMore()" (click)="loadMore()">
          {{ 'portalRequests.more' | transloco }}
        </button>
      }
    }
  `,
})
export class MyRequestsPage {
  /** Slug of the portal, from the parent route. */
  readonly slug = input.required<string>();

  private readonly api = inject(Api);
  private readonly language = inject(LocaleService).language;
  protected readonly portal = inject(CurrentPortal);
  protected readonly columns = ['key', 'summary', 'status', 'updatedAt'];

  /** The first page, for a requester signed in, with labels in their language. */
  protected readonly page = resource({
    params: () => (this.portal.viewer() ? { slug: this.slug(), language: this.language() } : undefined),
    loader: ({ params }) => this.api.invoke(listPortalRequests, { slug: params.slug, limit: PAGE_SIZE, 'Accept-Language': params.language }),
  });
  /** What is listed: the first page, then the pages loaded after it. */
  protected readonly list = linkedSignal<PortalRequestPage | undefined, { items: readonly PortalRequestSummary[]; cursor: string | null }>({
    source: () => (this.page.hasValue() ? this.page.value() : undefined),
    computation: (page) => ({ items: page?.items ?? [], cursor: page?.nextCursor ?? null }),
  });
  protected readonly loadingMore = signal(false);
  protected readonly moreErrorKey = signal<string | null>(null);

  protected category(request: PortalRequestSummary) {
    return chipCategory(request.status.category);
  }

  protected async loadMore(): Promise<void> {
    const cursor = this.list().cursor;
    if (!cursor) return;
    this.loadingMore.set(true);
    this.moreErrorKey.set(null);
    try {
      const next = await this.api.invoke(listPortalRequests, { slug: this.slug(), limit: PAGE_SIZE, cursor, 'Accept-Language': this.language() });
      this.list.update((list) => ({ items: [...list.items, ...next.items], cursor: next.nextCursor ?? null }));
    } catch (error) {
      this.moreErrorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
    } finally {
      this.loadingMore.set(false);
    }
  }
}
