import { Component, Injectable, effect, inject, input, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatTabsModule } from '@angular/material/tabs';
import { Router, RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  ConfirmDialog,
  ConfirmDialogData,
  ErrorState,
  Portal,
  deletePortal,
  errorTranslationKey,
  getPortal,
  isApiProblem,
  setPortalPublication,
} from 'ui';

import { PortalStateChip } from './portal-state-chip';

/**
 * The portal the settings page shows, shared with its tabs: they read it
 * and put back the version they saved.
 */
@Injectable()
export class PortalContext {
  readonly portal = signal<Portal | null>(null);
}

/** Tabs of a portal's settings (mockup 23). */
export const PORTAL_TABS = [
  { path: 'general', labelKey: 'portals.tabs.general' },
  { path: 'request-types', labelKey: 'portals.tabs.requestTypes' },
  { path: 'invitations', labelKey: 'portals.tabs.invitations' },
  { path: 'appearance', labelKey: 'portals.tabs.appearance' },
  { path: 'emails', labelKey: 'portals.tabs.emails' },
] as const;

/**
 * Settings of a portal (mockup 23, L13-US01): its state, project and
 * address; "View the portal" (a draft opens as a preview for tenant
 * admins), publish or unpublish, delete while unpublished; routed tabs.
 */
@Component({
  selector: 'app-portal-settings-page',
  imports: [ErrorState, MatButtonModule, MatIconModule, MatProgressBarModule, MatTabsModule, PortalStateChip, RouterLink, RouterLinkActive, RouterOutlet, TranslocoPipe],
  providers: [PortalContext],
  styleUrl: './portal-settings-page.scss',
  template: `
    @if (loaded.isLoading() && !context.portal()) {
      <mat-progress-bar mode="indeterminate" [attr.aria-label]="'state.loading' | transloco" />
    } @else if (loaded.error()) {
      <ui-error-state [error]="loaded.error()" [headingLevel]="1" (retry)="loaded.reload()" />
    } @else if (context.portal(); as portal) {
      <nav class="eyebrow" [attr.aria-label]="'portals.settings.breadcrumb' | transloco">
        <a routerLink="/portals">{{ 'nav.portals' | transloco }}</a> › {{ portal.name }}
      </nav>
      <div class="header">
        <div class="heading">
          <h1 class="title">{{ portal.name }}</h1>
          <div class="facts">
            <app-portal-state-chip [published]="portal.published" />
            <span class="fact">{{ 'portals.settings.project' | transloco: { name: portal.project.name, key: portal.project.key } }}</span>
            <span class="fact">{{ portal.path }}</span>
          </div>
        </div>
        <div class="actions">
          <a matButton="outlined" [href]="portal.path" target="_blank" rel="noopener">
            <mat-icon aria-hidden="true">open_in_new</mat-icon>
            {{ (portal.published ? 'portals.settings.view' : 'portals.settings.preview') | transloco }}
            <span class="cdk-visually-hidden">{{ 'portals.settings.newWindow' | transloco }}</span>
          </a>
          @if (portal.published) {
            <button matButton="tonal" type="button" [disabled]="busy()" (click)="unpublish(portal)">{{ 'portals.settings.unpublish' | transloco }}</button>
          } @else {
            <button matButton="outlined" type="button" class="delete" [disabled]="busy()" (click)="remove(portal)">{{ 'portals.settings.delete' | transloco }}</button>
            <button matButton="filled" type="button" [disabled]="busy()" (click)="publish(portal)">{{ 'portals.settings.publish' | transloco }}</button>
          }
        </div>
      </div>
      @if (notice(); as notice) {
        <p class="message" [class.info]="notice.ok" [class.error]="!notice.ok" [attr.role]="notice.ok ? 'status' : 'alert'">
          {{ notice.key | transloco }}
        </p>
      }
      <nav mat-tab-nav-bar [tabPanel]="panel" [attr.aria-label]="'portals.settings.tabsLabel' | transloco">
        @for (tab of tabs; track tab.path) {
          <a mat-tab-link [routerLink]="tab.path" routerLinkActive #active="routerLinkActive" [active]="active.isActive">
            {{ tab.labelKey | transloco }}
          </a>
        }
      </nav>
      <mat-tab-nav-panel #panel class="panel">
        <router-outlet />
      </mat-tab-nav-panel>
    }
  `,
})
export class PortalSettingsPage {
  /** Id of the portal, from the route. */
  readonly id = input.required<string>();

  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);
  private readonly router = inject(Router);
  protected readonly context = inject(PortalContext);
  protected readonly tabs = PORTAL_TABS;
  protected readonly busy = signal(false);
  protected readonly notice = signal<{ ok: boolean; key: string } | null>(null);

  protected readonly loaded = resource({
    params: () => this.id(),
    loader: ({ params }) => this.api.invoke(getPortal, { id: params }),
  });

  constructor() {
    effect(() => {
      if (this.loaded.hasValue()) this.context.portal.set(this.loaded.value());
    });
  }

  protected publish(portal: Portal): void {
    void this.setPublished(portal, true);
  }

  protected unpublish(portal: Portal): void {
    this.confirm('portals.settings.unpublishTitle', 'portals.settings.unpublishMessage', 'portals.settings.unpublish', portal, () =>
      this.setPublished(portal, false),
    );
  }

  protected remove(portal: Portal): void {
    this.confirm('portals.settings.deleteTitle', 'portals.settings.deleteMessage', 'portals.settings.delete', portal, async () => {
      await this.run(async () => {
        await this.api.invoke(deletePortal, { id: portal.id, 'If-Match': `"${portal.version}"` });
        void this.router.navigate(['/portals']);
      });
    });
  }

  private async setPublished(portal: Portal, published: boolean): Promise<void> {
    await this.run(async () => {
      const saved = await this.api.invoke(setPortalPublication, {
        id: portal.id,
        'If-Match': `"${portal.version}"`,
        body: { published },
      });
      this.context.portal.set(saved);
      this.notice.set({ ok: true, key: published ? 'portals.settings.published' : 'portals.settings.unpublished' });
    });
  }

  private async run(action: () => Promise<void>): Promise<void> {
    this.busy.set(true);
    this.notice.set(null);
    try {
      await action();
    } catch (error) {
      this.notice.set({ ok: false, key: isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown') });
    } finally {
      this.busy.set(false);
    }
  }

  private confirm(titleKey: string, messageKey: string, confirmKey: string, portal: Portal, then: () => Promise<void>): void {
    this.dialog
      .open<ConfirmDialog, ConfirmDialogData, boolean>(ConfirmDialog, {
        data: { titleKey, messageKey, confirmKey, params: { name: portal.name } },
        width: 'min(480px, 100vw)',
      })
      .afterClosed()
      .subscribe((confirmed) => {
        if (confirmed) void then();
      });
  }
}
