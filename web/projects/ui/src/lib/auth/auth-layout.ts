import { Component, inject, input } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatIconModule } from '@angular/material/icon';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';

import { SourceLink } from '../components/source-link';
import { LANGUAGES, LANGUAGE_NAMES, LocaleService } from '../i18n/locale.service';

/**
 * Frame of the pages shown before signing in (mockup 07): the product name,
 * one card holding the page, and the language choice below it with the
 * links to the accessibility statement and the source code. `wide` for a page to read.
 *
 * ```html
 * <ui-auth-layout>
 *   <h1>…</h1>
 *   <form>…</form>
 * </ui-auth-layout>
 * ```
 */
@Component({
  selector: 'ui-auth-layout',
  imports: [MatButtonModule, MatIconModule, RouterLink, SourceLink, TranslocoPipe],
  styleUrl: './auth-layout.scss',
  template: `
    <div class="page">
      <header class="brand">
        <mat-icon class="brand-icon" aria-hidden="true">{{ brandIcon() }}</mat-icon>
        <span class="brand-name">{{ appNameKey() | transloco }}</span>
      </header>
      <main class="card" [class.wide]="wide()">
        <ng-content />
      </main>
      <footer class="footer">
        <nav class="languages" [attr.aria-label]="'auth.languages' | transloco">
          @for (language of languages; track language) {
            <button
              matButton
              type="button"
              [attr.lang]="language"
              [attr.aria-pressed]="locale.language() === language"
              (click)="locale.use(language)"
            >
              {{ names[language] }}
            </button>
          }
        </nav>
        <a class="accessibility" routerLink="/accessibility">{{ 'accessibility.status' | transloco }}</a>
        <ui-source-link />
      </footer>
    </div>
  `,
})
export class AuthLayout {
  /** Translation key of the product name. */
  readonly appNameKey = input('app.name');
  /** Material Symbols name of the product icon. */
  readonly brandIcon = input('deployed_code');
  /** A wider card, for a page to read rather than a form. */
  readonly wide = input(false);

  protected readonly locale = inject(LocaleService);
  protected readonly languages = LANGUAGES;
  protected readonly names = LANGUAGE_NAMES;
}
