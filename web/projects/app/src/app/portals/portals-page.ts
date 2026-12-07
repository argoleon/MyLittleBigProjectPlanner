import { Component, computed, inject, resource } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatTableModule } from '@angular/material/table';
import { Router, RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, EmptyState, ErrorState, Portal, listPortals } from 'ui';

import { PortalCreateDialog } from './portal-create-dialog';
import { PortalStateChip } from './portal-state-chip';

/**
 * Portals of the organization (specification §11, L13-US01), for tenant
 * admins: each opens its settings; "New portal" creates a draft.
 */
@Component({
  selector: 'app-portals-page',
  imports: [EmptyState, ErrorState, MatButtonModule, MatIconModule, MatProgressBarModule, MatTableModule, PortalStateChip, RouterLink, TranslocoPipe],
  styleUrl: './portals-page.scss',
  template: `
    <div class="header">
      <h1 class="title">{{ 'nav.portals' | transloco }}</h1>
      <button matButton="filled" type="button" (click)="create()">
        <mat-icon aria-hidden="true">add</mat-icon>
        {{ 'portals.new' | transloco }}
      </button>
    </div>

    @if (list.error()) {
      <ui-error-state [error]="list.error()" [headingLevel]="2" (retry)="list.reload()" />
    } @else if (!list.hasValue()) {
      <mat-progress-bar mode="indeterminate" [attr.aria-label]="'portals.loading' | transloco" />
    } @else if (portals().length === 0) {
      <ui-empty-state icon="support_agent" [title]="'portals.empty' | transloco" [message]="'portals.emptyHint' | transloco" />
    } @else {
      <div class="table-card">
        <table mat-table [dataSource]="portals()" [trackBy]="trackPortal" class="table">
          <caption class="cdk-visually-hidden">{{ 'portals.caption' | transloco }}</caption>

          <ng-container matColumnDef="name">
            <th mat-header-cell *matHeaderCellDef scope="col">{{ 'portals.columns.name' | transloco }}</th>
            <td mat-cell *matCellDef="let row">
              <a class="name" [routerLink]="['/portals', row.id, 'general']">{{ row.name }}</a>
              <span class="secondary">{{ row.path }}</span>
            </td>
          </ng-container>

          <ng-container matColumnDef="project">
            <th mat-header-cell *matHeaderCellDef scope="col">{{ 'portals.columns.project' | transloco }}</th>
            <td mat-cell *matCellDef="let row">{{ row.project.name }} ({{ row.project.key }})</td>
          </ng-container>

          <ng-container matColumnDef="visibility">
            <th mat-header-cell *matHeaderCellDef scope="col">{{ 'portals.columns.visibility' | transloco }}</th>
            <td mat-cell *matCellDef="let row">{{ 'portals.visibility.' + row.visibility + '.label' | transloco }}</td>
          </ng-container>

          <ng-container matColumnDef="state">
            <th mat-header-cell *matHeaderCellDef scope="col">{{ 'portals.columns.state' | transloco }}</th>
            <td mat-cell *matCellDef="let row"><app-portal-state-chip [published]="row.published" /></td>
          </ng-container>

          <tr mat-header-row *matHeaderRowDef="columns"></tr>
          <tr mat-row *matRowDef="let row; columns: columns"></tr>
        </table>
      </div>
    }
  `,
})
export class PortalsPage {
  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);
  private readonly router = inject(Router);

  protected readonly list = resource({ loader: () => this.api.invoke(listPortals) });
  protected readonly portals = computed<readonly Portal[]>(() => (this.list.hasValue() ? this.list.value().items : []));
  protected readonly columns = ['name', 'project', 'visibility', 'state'];
  protected readonly trackPortal = (_: number, portal: Portal) => portal.id;

  protected create(): void {
    this.dialog
      .open<PortalCreateDialog, void, Portal>(PortalCreateDialog, { width: 'min(560px, 100vw)', autoFocus: 'first-tabbable' })
      .afterClosed()
      .subscribe((portal) => {
        // On to its settings, to complete it.
        if (portal) void this.router.navigate(['/portals', portal.id, 'general']);
      });
  }
}
