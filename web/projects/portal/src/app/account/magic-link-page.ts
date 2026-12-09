import { Component, inject, input, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, signInWithMagicLink } from 'ui';

import { keyOf, portalExits } from './account';

/**
 * Page of an emailed sign-in link (L13-US04). Signing in takes a click: a
 * mail scanner opening the link must not use it up. The link works once,
 * within 15 minutes; a refused one offers to ask for another.
 */
@Component({
  selector: 'portal-magic-link-page',
  imports: [MatButtonModule, RouterLink, TranslocoPipe],
  styleUrl: './account-page.scss',
  template: `
    <section class="card" aria-labelledby="magic-link-title">
      <h1 class="title" id="magic-link-title">{{ 'portalAccount.magicLink.title' | transloco }}</h1>
      @if (!token()) {
        <p class="message error" role="alert">{{ 'portalAccount.join.missingToken' | transloco }}</p>
        <a class="link" [routerLink]="['/', slug(), 'sign-in']">{{ 'portalAccount.magicLink.again' | transloco }}</a>
      } @else if (errorKey(); as key) {
        <p class="message error" role="alert">{{ key | transloco }}</p>
        <a class="link" [routerLink]="['/', slug(), 'sign-in']">{{ 'portalAccount.magicLink.again' | transloco }}</a>
      } @else {
        <p class="subtitle">{{ 'portalAccount.magicLink.intro' | transloco }}</p>
        <button class="submit" matButton="filled" type="button" [disabled]="busy()" (click)="signIn()">
          {{ 'portalAccount.magicLink.submit' | transloco }}
        </button>
      }
    </section>
  `,
})
export class MagicLinkPage {
  /** Slug of the portal, from the route. */
  readonly slug = input.required<string>();
  /** Token of the emailed link (query parameter). */
  readonly token = input<string>();

  private readonly api = inject(Api);
  private readonly exits = portalExits();
  protected readonly busy = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  protected async signIn(): Promise<void> {
    const token = this.token();
    if (!token) return;
    this.busy.set(true);
    try {
      await this.api.invoke(signInWithMagicLink, { slug: this.slug(), body: { token } });
      this.exits.open(`/${this.slug()}`);
    } catch (error) {
      this.errorKey.set(keyOf(error));
      this.busy.set(false);
    }
  }
}
