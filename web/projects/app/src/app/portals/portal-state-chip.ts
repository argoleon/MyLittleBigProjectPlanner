import { Component, input } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';

/** "Published" or "Draft" label of a portal. */
@Component({
  selector: 'app-portal-state-chip',
  imports: [TranslocoPipe],
  styleUrl: './portal-state-chip.scss',
  template: `<span class="chip" [class.published]="published()">{{ (published() ? 'portals.state.published' : 'portals.state.draft') | transloco }}</span>`,
})
export class PortalStateChip {
  readonly published = input.required<boolean>();
}
