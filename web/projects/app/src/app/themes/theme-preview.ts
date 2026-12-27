import { Component, ElementRef, effect, input, viewChildren } from '@angular/core';
import { MatIconModule } from '@angular/material/icon';
import { TranslocoPipe } from '@jsverse/transloco';
import { Corners } from 'ui';
import { ThemeColors, customThemeVariables } from 'ui/custom-theme';

/** A page of the application in small, light and dark, in the colors of a theme being edited. */
@Component({
  selector: 'app-theme-preview',
  imports: [MatIconModule, TranslocoPipe],
  styleUrl: './theme-preview.scss',
  template: `
    @for (scheme of schemes; track scheme) {
      <p class="scheme">{{ 'shell.theme.' + scheme | transloco }}</p>
      <div #pane class="pane" [class.dark]="scheme === 'dark'" [attr.data-scheme]="scheme" [attr.data-corners]="corners()" inert>
        <div class="navigation">
          <span class="entry selected">{{ 'themes.sample.current' | transloco }}</span>
          <span class="entry">{{ 'themes.sample.other' | transloco }}</span>
        </div>
        <div class="page">
          <p class="title">{{ 'themes.sample.title' | transloco }}</p>
          <p class="muted">{{ 'themes.sample.muted' | transloco }}</p>
          <div class="panel">
            <span class="label highlight">{{ 'themes.sample.highlight' | transloco }}</span>
            <span class="label accent">{{ 'themes.sample.accent' | transloco }}</span>
            <span class="link">{{ 'themes.sample.link' | transloco }}</span>
          </div>
          <div class="actions">
            <span class="button outlined">{{ 'dialog.cancel' | transloco }}</span>
            <span class="button filled"><mat-icon aria-hidden="true">check</mat-icon>{{ 'themes.sample.save' | transloco }}</span>
          </div>
        </div>
      </div>
    }
  `,
})
export class ThemePreview {
  readonly colors = input.required<ThemeColors>();
  readonly corners = input.required<Corners>();

  protected readonly schemes = ['light', 'dark'] as const;
  private readonly panes = viewChildren<ElementRef<HTMLElement>>('pane');

  constructor() {
    effect(() => {
      const variables = Object.entries(customThemeVariables(this.colors()));
      for (const pane of this.panes()) {
        for (const [name, value] of variables) pane.nativeElement.style.setProperty(name, value);
      }
    });
  }
}
