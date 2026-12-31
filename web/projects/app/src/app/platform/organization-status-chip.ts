import { Component, input } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';
import { TenantStatus } from 'ui';

/** "Active" or "Deletion in progress" label of an organization. */
@Component({
  selector: 'app-organization-status-chip',
  imports: [TranslocoPipe],
  styleUrl: '../portals/portal-state-chip.scss',
  template: `<span class="chip" [class.published]="status() === 'active'">{{ 'platform.status.' + status() | transloco }}</span>`,
})
export class OrganizationStatusChip {
  readonly status = input.required<TenantStatus>();
}
