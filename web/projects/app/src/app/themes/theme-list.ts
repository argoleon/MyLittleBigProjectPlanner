import { Component, input, output } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatIconModule } from '@angular/material/icon';
import { TranslocoPipe } from '@jsverse/transloco';
import { Theme } from 'ui';

/** Custom themes, each with its colors, to change or delete. */
@Component({
  selector: 'app-theme-list',
  imports: [MatButtonModule, MatIconModule, TranslocoPipe],
  styleUrl: './theme-list.scss',
  template: `
    <ul class="rows">
      @for (theme of themes(); track theme.id) {
        <li class="row">
          <span class="swatches" aria-hidden="true">
            <span class="swatch" [style.background-color]="theme.primaryColor"></span>
            @if (theme.accentColor) {
              <span class="swatch" [style.background-color]="theme.accentColor"></span>
            }
          </span>
          <span class="text">
            <span class="name">{{ theme.name }}</span>
            <span class="detail">
              {{ 'themes.modes.' + theme.mode | transloco }} · {{ 'themes.corners.' + theme.corners | transloco }}
            </span>
          </span>
          @if (theme.id === markedId()) {
            <span class="mark">{{ markLabel() }}</span>
          }
          <button matIconButton type="button" (click)="edited.emit(theme)" [attr.aria-label]="'themes.editOf' | transloco: { name: theme.name }">
            <mat-icon aria-hidden="true">edit</mat-icon>
          </button>
          <button matIconButton type="button" (click)="removed.emit(theme)" [attr.aria-label]="'themes.deleteOf' | transloco: { name: theme.name }">
            <mat-icon aria-hidden="true">delete</mat-icon>
          </button>
        </li>
      }
    </ul>
  `,
})
export class ThemeListRows {
  readonly themes = input.required<readonly Theme[]>();
  /** The theme marked with `markLabel`: the default, the one in use. */
  readonly markedId = input<string | null>(null);
  readonly markLabel = input.required<string>();
  readonly edited = output<Theme>();
  readonly removed = output<Theme>();
}
