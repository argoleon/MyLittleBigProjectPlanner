import { Component } from '@angular/core';
import { MatTabsModule } from '@angular/material/tabs';
import { RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';

/** Tabs of the platform administration. */
export const PLATFORM_TABS = [
  { path: 'organizations', labelKey: 'platform.tabs.organizations' },
  { path: 'accounts', labelKey: 'platform.tabs.accounts' },
] as const;

/**
 * Administration of the platform (specification §3, L18-US04), for its super
 * admins: the organizations, and the erasure of global accounts.
 */
@Component({
  selector: 'app-platform-page',
  imports: [MatTabsModule, RouterLink, RouterLinkActive, RouterOutlet, TranslocoPipe],
  styleUrl: '../admin/admin-page.scss',
  template: `
    <h1 class="title">{{ 'nav.platform' | transloco }}</h1>
    <nav mat-tab-nav-bar [tabPanel]="panel" [attr.aria-label]="'platform.tabs.label' | transloco">
      @for (tab of tabs; track tab.path) {
        <a mat-tab-link [routerLink]="tab.path" routerLinkActive #active="routerLinkActive" [active]="active.isActive">
          {{ tab.labelKey | transloco }}
        </a>
      }
    </nav>
    <mat-tab-nav-panel #panel class="panel">
      <router-outlet />
    </mat-tab-nav-panel>
  `,
})
export class PlatformPage {
  protected readonly tabs = PLATFORM_TABS;
}
