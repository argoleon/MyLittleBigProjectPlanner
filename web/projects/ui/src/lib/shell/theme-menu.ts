import { Component, computed, inject } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDividerModule } from '@angular/material/divider';
import { MatIconModule } from '@angular/material/icon';
import { MatMenuModule } from '@angular/material/menu';
import { TranslocoPipe } from '@jsverse/transloco';

import { THEME_MODES, ThemeMode, ThemeOption, ThemeService } from '../theming/theme.service';

const ICONS: Readonly<Record<ThemeMode, string>> = {
  system: 'brightness_auto',
  light: 'light_mode',
  dark: 'dark_mode',
};

const GROUPS: readonly ThemeOption['group'][] = ['product', 'organization', 'personal'];

/**
 * Icon button choosing the mode (the system's, light or dark) and the theme:
 * the product's, and in the application the organization's and one's own.
 */
@Component({
  selector: 'ui-theme-menu',
  imports: [MatButtonModule, MatDividerModule, MatIconModule, MatMenuModule, TranslocoPipe],
  styleUrl: './theme-menu.scss',
  template: `
    <button
      matIconButton
      type="button"
      [matMenuTriggerFor]="menu"
      [attr.aria-label]="
        'shell.theme.label'
          | transloco: { mode: ('shell.theme.' + theme.mode() | transloco), theme: current()?.name ?? (current()?.labelKey ?? '' | transloco) }
      "
    >
      <mat-icon aria-hidden="true">{{ icons[theme.mode()] }}</mat-icon>
    </button>
    <mat-menu #menu="matMenu">
      <div role="group" [attr.aria-label]="'shell.theme.mode' | transloco">
        @for (mode of modes; track mode) {
          <button
            mat-menu-item
            type="button"
            role="menuitemradio"
            [attr.aria-checked]="theme.mode() === mode"
            (click)="theme.use(mode)"
          >
            <mat-icon aria-hidden="true">{{ icons[mode] }}</mat-icon>
            <span>{{ 'shell.theme.' + mode | transloco }}</span>
          </button>
        }
      </div>
      @for (group of groups(); track group.name) {
        <mat-divider />
        <div role="group" [attr.aria-label]="'shell.theme.groups.' + group.name | transloco">
          <p class="group" aria-hidden="true">{{ 'shell.theme.groups.' + group.name | transloco }}</p>
          @for (option of group.options; track option.id) {
            <button
              mat-menu-item
              type="button"
              role="menuitemradio"
              [attr.aria-checked]="theme.selected() === option.id"
              (click)="theme.pick(option.id)"
            >
              <mat-icon aria-hidden="true">{{ theme.selected() === option.id ? 'check' : 'palette' }}</mat-icon>
              <span>{{ option.name ?? (option.labelKey ?? '' | transloco) }}</span>
            </button>
          }
        </div>
      }
    </mat-menu>
  `,
})
export class ThemeMenu {
  protected readonly theme = inject(ThemeService);
  protected readonly modes = THEME_MODES;
  protected readonly icons = ICONS;
  /** The themes offered, by origin; the origins without any are left out. */
  protected readonly groups = computed(() =>
    GROUPS.map((name) => ({ name, options: this.theme.options().filter((option) => option.group === name) })).filter(
      ({ options }) => options.length > 0,
    ),
  );
  protected readonly current = computed(() => this.theme.options().find((option) => option.id === this.theme.selected()));
}
