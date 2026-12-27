import { Component, computed, inject, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatSelectChange, MatSelectModule } from '@angular/material/select';
import { TranslocoPipe } from '@jsverse/transloco';
import { ErrorState, ThemeOption, pickedFromList } from 'ui';

import { AppThemes } from './app-themes';
import { ThemeActions } from './theme-actions';
import { ThemeListRows } from './theme-list';

const GROUPS: readonly ThemeOption['group'][] = ['product', 'organization', 'personal'];

/**
 * "Theme" card of My account: the theme seen in this organization, and the
 * themes the account made for itself, found in all its organizations. A
 * theme just made is chosen.
 */
@Component({
  selector: 'app-my-themes-card',
  imports: [ErrorState, MatButtonModule, MatFormFieldModule, MatIconModule, MatProgressBarModule, MatSelectModule, ThemeListRows, TranslocoPipe],
  providers: [ThemeActions],
  styleUrl: './my-themes-card.scss',
  template: `
    <section class="card" aria-labelledby="themes-title">
      <h2 id="themes-title" class="card-title">{{ 'themes.mine.title' | transloco }}</h2>
      @if (actions.notice(); as notice) {
        <p class="message" [class.info]="notice.ok" [class.error]="!notice.ok" [attr.role]="notice.ok ? 'status' : 'alert'">
          {{ notice.messageKey | transloco: notice.params }}
        </p>
      }
      @if (themes.mine(); as mine) {
        <mat-form-field appearance="outline" class="field" subscriptSizing="dynamic">
          <mat-label>{{ 'themes.mine.choice' | transloco }}</mat-label>
          <mat-select [value]="themes.selected()" (selectionChange)="choose($event)">
            @for (group of groups(); track group.name) {
              <mat-optgroup [label]="'shell.theme.groups.' + group.name | transloco">
                @for (option of group.options; track option.id) {
                  <mat-option [value]="option.id">{{ option.name ?? (option.labelKey ?? '' | transloco) }}</mat-option>
                }
              </mat-optgroup>
            }
          </mat-select>
        </mat-form-field>
        <p class="hint">{{ 'themes.mine.hint' | transloco: { limit: mine.limit } }}</p>
        <app-theme-list
          [themes]="mine.items"
          [markedId]="mine.choice.kind === 'personal' ? (mine.choice.themeId ?? null) : null"
          [markLabel]="'themes.mine.inUse' | transloco"
          (edited)="actions.edit({ owner: 'personal', theme: $event })"
          (removed)="actions.remove('personal', $event)"
        />
        @if (mine.items.length < mine.limit) {
          <button matButton="outlined" type="button" class="add" (click)="create()">
            <mat-icon aria-hidden="true">add</mat-icon>
            {{ 'themes.add' | transloco }}
          </button>
        } @else {
          <p class="hint">{{ 'themes.limitReached' | transloco: { limit: mine.limit } }}</p>
        }
      } @else if (loadError()) {
        <ui-error-state [error]="loadError()" [headingLevel]="3" (retry)="load()" />
      } @else {
        <mat-progress-bar mode="indeterminate" [attr.aria-label]="'state.loading' | transloco" />
      }
    </section>
  `,
})
export class MyThemesCard {
  protected readonly themes = inject(AppThemes);
  protected readonly actions = inject(ThemeActions);
  protected readonly loadError = signal<unknown>(null);

  protected readonly groups = computed(() =>
    GROUPS.map((name) => ({ name, options: this.themes.options().filter((option) => option.group === name) })).filter(
      ({ options }) => options.length > 0,
    ),
  );

  constructor() {
    this.load();
  }

  protected load(): void {
    this.loadError.set(null);
    this.themes.load().catch((error: unknown) => this.loadError.set(error));
  }

  // Saved only from the open list, not at each arrow key (RGAA 7.4).
  protected async choose(change: MatSelectChange<string>): Promise<void> {
    if (!pickedFromList(change, this.themes.selected())) return;
    await this.actions.run(() => this.themes.choose(change.value), { ok: true, messageKey: 'themes.mine.chosen' });
    change.source.value = this.themes.selected();
  }

  protected async create(): Promise<void> {
    const created = await this.actions.edit({ owner: 'personal' });
    if (!created) return;
    await this.actions.run(() => this.themes.choose(`personal:${created.id}`), {
      ok: true,
      messageKey: 'themes.mine.created',
      params: { name: created.name },
    });
  }
}
