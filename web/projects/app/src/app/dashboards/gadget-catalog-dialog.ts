import { Component } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDialogModule } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatListModule } from '@angular/material/list';
import { TranslocoPipe } from '@jsverse/transloco';

import { GADGET_CATALOG } from './dashboard-layout';

/**
 * The catalog of gadgets (L14-US01): each kind with what it shows. Closes
 * with the kind chosen.
 */
@Component({
  selector: 'app-gadget-catalog-dialog',
  imports: [MatButtonModule, MatDialogModule, MatIconModule, MatListModule, TranslocoPipe],
  template: `
    <h2 mat-dialog-title>{{ 'dashboards.catalog.title' | transloco }}</h2>
    <mat-dialog-content>
      <mat-action-list>
        @for (info of catalog; track info.kind) {
          <button mat-list-item type="button" class="kind" [mat-dialog-close]="info.kind">
            <mat-icon matListItemIcon aria-hidden="true">{{ info.icon }}</mat-icon>
            <span matListItemTitle>{{ info.titleKey | transloco }}</span>
            <span matListItemLine>{{ info.descriptionKey | transloco }}</span>
          </button>
        }
      </mat-action-list>
    </mat-dialog-content>
    <mat-dialog-actions align="end">
      <button matButton type="button" mat-dialog-close>{{ 'dialog.cancel' | transloco }}</button>
    </mat-dialog-actions>
  `,
})
export class GadgetCatalogDialog {
  protected readonly catalog = GADGET_CATALOG;
}
