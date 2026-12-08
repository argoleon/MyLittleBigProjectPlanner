import { Component, inject } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDividerModule } from '@angular/material/divider';
import { MatIconModule } from '@angular/material/icon';
import { MatMenuModule } from '@angular/material/menu';
import { MatToolbarModule } from '@angular/material/toolbar';
import { RouterLink, RouterOutlet } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, LEAVE_APPLICATION, LanguageMenu, ThemeMenu, signOutOfPortal } from 'ui';

import { CurrentPortal } from './current-portal';

/**
 * Shell of the request portal: a top app bar, no drawer (mockup 06). Once
 * a portal is open, the bar shows its name, and who is signed in with a
 * menu (My requests, sign out), or a link to sign in. The portal's logo
 * and brand color come with its appearance settings (L13-US07).
 */
@Component({
  selector: 'portal-root',
  imports: [LanguageMenu, MatButtonModule, MatDividerModule, MatIconModule, MatMenuModule, MatToolbarModule, RouterLink, RouterOutlet, ThemeMenu, TranslocoPipe],
  styleUrl: './app.scss',
  template: `
    <header>
      <mat-toolbar class="top-bar">
        <mat-icon class="brand-icon" aria-hidden="true">support_agent</mat-icon>
        @if (portal.site(); as site) {
          <a class="brand-name" [routerLink]="['/', site.slug]">{{ site.name }}</a>
        } @else {
          <span class="brand-name">{{ 'app.portalName' | transloco }}</span>
        }
        <span class="spacer"></span>
        <ui-language-menu />
        <ui-theme-menu />
        @if (portal.site(); as site) {
          @if (portal.viewer(); as viewer) {
            <button
              matIconButton
              type="button"
              class="account"
              [matMenuTriggerFor]="account"
              [attr.aria-label]="'auth.account.menu' | transloco: { name: viewer.name }"
            >
              <mat-icon aria-hidden="true">account_circle</mat-icon>
            </button>
            <mat-menu #account="matMenu" xPosition="before">
              <p class="who">{{ viewer.name }}</p>
              <mat-divider />
              <a mat-menu-item [routerLink]="['/', site.slug, 'requests']">
                <mat-icon aria-hidden="true">list_alt</mat-icon>
                <span>{{ 'portalRequests.title' | transloco }}</span>
              </a>
              <button mat-menu-item type="button" class="sign-out" (click)="signOut(site.slug)">
                <mat-icon aria-hidden="true">logout</mat-icon>
                <span>{{ 'auth.account.signOut' | transloco }}</span>
              </button>
            </mat-menu>
          } @else {
            <a matButton="filled" class="sign-in" [href]="portal.signInHref()">
              <mat-icon aria-hidden="true">login</mat-icon>
              {{ 'portalSite.signIn' | transloco }}
            </a>
          }
        }
      </mat-toolbar>
    </header>
    <main id="main" class="main">
      <router-outlet />
    </main>
  `,
})
export class App {
  protected readonly portal = inject(CurrentPortal);
  private readonly api = inject(Api);
  private readonly leave = inject(LEAVE_APPLICATION);

  /** Signs out, then opens the portal again from scratch, as a visitor without an account. */
  protected async signOut(slug: string): Promise<void> {
    try {
      await this.api.invoke(signOutOfPortal, { slug });
    } catch {
      // The session ends anyway on this side; the server forgets it later.
    }
    this.leave(this.portal.hrefOf(`/${slug}`));
  }
}
