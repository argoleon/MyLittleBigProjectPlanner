import { Component, DOCUMENT, inject, input } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';

/**
 * "Skip to content" (RGAA 12.7): the first element of the page, shown once
 * it has the focus; moves the focus to the element `target` (an id, the
 * main area by default, which needs `tabindex="-1"`) without navigating.
 */
@Component({
  selector: 'ui-skip-link',
  imports: [TranslocoPipe],
  template: `<a class="skip-link" [href]="'#' + target()" (click)="skip($event)">{{ 'shell.skipToContent' | transloco }}</a>`,
  styles: `
    .skip-link {
      position: absolute;
      z-index: 10;
      top: var(--app-space-2);
      left: var(--app-space-2);
      padding: var(--app-space-2) var(--app-space-4);
      border-radius: var(--mat-sys-corner-small);
      background: var(--mat-sys-inverse-surface);
      color: var(--mat-sys-inverse-on-surface);
      font: var(--mat-sys-label-large);
      transform: translateY(-200%);

      &:focus {
        transform: none;
      }
    }
  `,
})
export class SkipLink {
  /** Id of the element the focus goes to. */
  readonly target = input('main');

  private readonly document = inject(DOCUMENT);

  protected skip(event: Event): void {
    event.preventDefault();
    this.document.getElementById(this.target())?.focus();
  }
}
