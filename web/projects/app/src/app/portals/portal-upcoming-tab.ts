import { Component, input } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';
import { EmptyState } from 'ui';

/** A tab of the portal settings whose story is still to come in L13. */
@Component({
  selector: 'app-portal-upcoming-tab',
  imports: [EmptyState, TranslocoPipe],
  template: `
    <ui-empty-state icon="construction" [title]="'page.comingSoon.title' | transloco" [message]="messageKey() | transloco" />
  `,
})
export class PortalUpcomingTab {
  /** From the route data. */
  readonly messageKey = input.required<string>();
}
