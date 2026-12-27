import { Component, inject, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatSelectChange, MatSelectModule } from '@angular/material/select';
import { TranslocoPipe } from '@jsverse/transloco';
import { EmptyState, ErrorState, PRODUCT_THEMES, ThemeDefault, ThemeList, pickedFromList } from 'ui';

import { AppThemes, choiceOf, optionIdOf } from '../themes/app-themes';
import { ThemeActions } from '../themes/theme-actions';
import { ThemeListRows } from '../themes/theme-list';

/**
 * "Themes" tab of the administration: the themes every member of the
 * organization may choose, and the default, shown to those who chose none.
 * Tenant admins only.
 */
@Component({
  selector: 'app-themes-tab',
  imports: [
    EmptyState,
    ErrorState,
    MatButtonModule,
    MatFormFieldModule,
    MatIconModule,
    MatProgressBarModule,
    MatSelectModule,
    ThemeListRows,
    TranslocoPipe,
  ],
  providers: [ThemeActions],
  styleUrl: './members-tab.scss',
  template: `
    <div class="toolbar">
      <p class="intro">{{ 'themes.organization.intro' | transloco }}</p>
      @if (themes.organization(); as list) {
        @if (list.items.length < list.limit) {
          <button matButton="filled" type="button" class="invite" (click)="actions.edit({ owner: 'organization' })">
            <mat-icon aria-hidden="true">add</mat-icon>
            {{ 'themes.add' | transloco }}
          </button>
        } @else {
          <p class="intro">{{ 'themes.limitReached' | transloco: { limit: list.limit } }}</p>
        }
      }
    </div>
    @if (actions.notice(); as notice) {
      <p class="message" [class.info]="notice.ok" [class.error]="!notice.ok" [attr.role]="notice.ok ? 'status' : 'alert'">
        {{ notice.messageKey | transloco: notice.params }}
      </p>
    }
    @if (themes.organization(); as list) {
      <div class="toolbar">
        <mat-form-field appearance="outline" class="search" subscriptSizing="dynamic">
          <mat-label>{{ 'themes.organization.default' | transloco }}</mat-label>
          <mat-select [value]="defaultId(list)" (selectionChange)="setDefault($event, list)">
            @for (option of productThemes; track option.id) {
              <mat-option [value]="option.id">{{ option.labelKey ?? '' | transloco }}</mat-option>
            }
            @for (theme of list.items; track theme.id) {
              <mat-option [value]="'organization:' + theme.id">{{ theme.name }}</mat-option>
            }
          </mat-select>
          <mat-hint>{{ 'themes.organization.defaultHint' | transloco }}</mat-hint>
        </mat-form-field>
      </div>
      @if (list.items.length === 0) {
        <ui-empty-state
          icon="palette"
          [title]="'themes.organization.empty' | transloco"
          [message]="'themes.organization.emptyHint' | transloco"
        />
      } @else {
        <app-theme-list
          [themes]="list.items"
          [markedId]="list.default.themeId ?? null"
          [markLabel]="'themes.organization.isDefault' | transloco"
          (edited)="actions.edit({ owner: 'organization', theme: $event })"
          (removed)="actions.remove('organization', $event)"
        />
      }
    } @else if (loadError()) {
      <ui-error-state [error]="loadError()" [headingLevel]="2" (retry)="load()" />
    } @else {
      <mat-progress-bar mode="indeterminate" [attr.aria-label]="'state.loading' | transloco" />
    }
  `,
})
export class ThemesTab {
  protected readonly themes = inject(AppThemes);
  protected readonly actions = inject(ThemeActions);
  protected readonly productThemes = PRODUCT_THEMES;
  protected readonly loadError = signal<unknown>(null);

  constructor() {
    this.load();
  }

  protected load(): void {
    this.loadError.set(null);
    this.themes.load().catch((error: unknown) => this.loadError.set(error));
  }

  protected defaultId(list: ThemeList): string {
    return optionIdOf(list.default);
  }

  // Saved only from the open list, not at each arrow key (RGAA 7.4).
  protected async setDefault(change: MatSelectChange<string>, list: ThemeList): Promise<void> {
    if (!pickedFromList(change, this.defaultId(list))) return;
    await this.actions.run(() => this.themes.setDefault(choiceOf(change.value) as ThemeDefault), {
      ok: true,
      messageKey: 'themes.organization.defaultSaved',
    });
    const saved = this.themes.organization();
    if (saved) change.source.value = this.defaultId(saved);
  }
}
