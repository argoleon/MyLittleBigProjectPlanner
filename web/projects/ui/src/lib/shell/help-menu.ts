import { Component, computed, inject, resource } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatIconModule } from '@angular/material/icon';
import { MatMenuModule } from '@angular/material/menu';
import { TranslocoPipe } from '@jsverse/transloco';

import { Api } from '../api/generated/api';
import { about } from '../api/generated/fn/system/about';
import { LocaleService } from '../i18n/locale.service';

/**
 * The guide of the latest release, while the API has not told the
 * installation's (`GET /api/v1/about`), or if it cannot.
 */
export const FALLBACK_USER_GUIDE =
  'https://github.com/argoleon/MyLittleBigProjectPlanner/blob/main/docs/{lang}/user-guide/README.md';

/** The interactive documentation the API serves. */
export const API_DOCS_PATH = '/api/v1/docs/';

/**
 * Icon button opening the help (L17-US06): the user guide in the
 * interface's language, at the installation's version or where `HELP_URL`
 * says, and the API documentation. Both open in a new tab, as their names
 * say.
 */
@Component({
  selector: 'ui-help-menu',
  imports: [MatButtonModule, MatIconModule, MatMenuModule, TranslocoPipe],
  template: `
    <button matIconButton type="button" [matMenuTriggerFor]="menu" [attr.aria-label]="'shell.help.label' | transloco">
      <mat-icon aria-hidden="true">help</mat-icon>
    </button>
    <mat-menu #menu="matMenu">
      <a
        mat-menu-item
        [href]="userGuide()"
        target="_blank"
        rel="noopener noreferrer"
        [attr.aria-label]="'shell.help.newTab' | transloco: { name: ('shell.help.userGuide' | transloco) }"
      >
        <mat-icon aria-hidden="true">menu_book</mat-icon>
        <span>{{ 'shell.help.userGuide' | transloco }}</span>
      </a>
      <a
        mat-menu-item
        [href]="apiDocs"
        target="_blank"
        rel="noopener noreferrer"
        [attr.aria-label]="'shell.help.newTab' | transloco: { name: ('shell.help.apiDocs' | transloco) }"
      >
        <mat-icon aria-hidden="true">api</mat-icon>
        <span>{{ 'shell.help.apiDocs' | transloco }}</span>
      </a>
    </mat-menu>
  `,
})
export class HelpMenu {
  private readonly api = inject(Api);
  private readonly locale = inject(LocaleService);
  private readonly about = resource({ loader: () => this.api.invoke(about) });

  protected readonly apiDocs = API_DOCS_PATH;
  protected readonly userGuide = computed(() => {
    const language = this.locale.language();
    const guides = this.about.hasValue() ? this.about.value().userGuide : {};
    return guides[language] ?? FALLBACK_USER_GUIDE.replace('{lang}', language);
  });
}
