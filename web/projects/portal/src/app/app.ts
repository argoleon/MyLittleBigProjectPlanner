import { DOCUMENT } from '@angular/common';
import { Component, computed, effect, inject } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDividerModule } from '@angular/material/divider';
import { MatIconModule } from '@angular/material/icon';
import { MatMenuModule } from '@angular/material/menu';
import { MatToolbarModule } from '@angular/material/toolbar';
import { RouterLink, RouterOutlet } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, LEAVE_APPLICATION, LanguageMenu, SkipLink, ThemeMenu, signOutOfPortal } from 'ui';

import { CurrentPortal } from './current-portal';

/**
 * Shell of the request portal: a top app bar, no drawer (mockup 06). On a
 * portal's pages, the bar shows its logo and name, and who is signed in
 * with a menu (My requests, sign out), or a link to sign in. The portal's
 * brand color (L13-US07) themes the whole page, overlays included: its
 * Material 3 scheme, light and dark, is derived at runtime
 * (`ui/portal-theme`, loaded only for a portal with a brand color).
 */
@Component({
  selector: 'portal-root',
  imports: [LanguageMenu, MatButtonModule, MatDividerModule, MatIconModule, MatMenuModule, MatToolbarModule, RouterLink, RouterOutlet, SkipLink, ThemeMenu, TranslocoPipe],
  styleUrl: './app.scss',
  template: `
    <ui-skip-link />
    <header>
      <mat-toolbar class="top-bar">
        @if (portal.appearance()?.logo; as logo) {
          <img
            class="brand-logo"
            [src]="logo.url"
            [width]="logo.width"
            [height]="logo.height"
            [alt]="'portalSite.logoAlt' | transloco: { name: brandName() }"
          />
        } @else {
          <mat-icon class="brand-icon" aria-hidden="true">support_agent</mat-icon>
        }
        @if (brandName(); as name) {
          <a class="brand-name" [routerLink]="['/', portal.slug()]">{{ name }}</a>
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
    <main id="main" class="main" tabindex="-1">
      <router-outlet />
    </main>
  `,
})
export class App {
  protected readonly portal = inject(CurrentPortal);
  private readonly api = inject(Api);
  private readonly leave = inject(LEAVE_APPLICATION);
  private readonly root = inject(DOCUMENT).documentElement;
  /** The portal's name, as soon as it is known. */
  protected readonly brandName = computed(() => this.portal.appearance()?.name ?? this.portal.site()?.name ?? null);
  /** Brand colors asked, to apply only the last one. */
  private themed = 0;
  /** Whether a brand color is applied. */
  private branded = false;

  constructor() {
    effect(() => void this.brand(this.portal.appearance()?.brandColor ?? null));
  }

  /** Themes the page with `color`, or gives it back the product's theme. */
  private async brand(color: string | null): Promise<void> {
    const asked = ++this.themed;
    if (!color && !this.branded) return;
    const theme = await import('ui/portal-theme');
    if (asked !== this.themed) return;
    if (color) theme.applyPortalTheme(this.root, color);
    else theme.clearPortalTheme(this.root);
    this.branded = !!color;
  }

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
