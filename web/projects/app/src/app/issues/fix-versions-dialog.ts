import { Component, computed, inject, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MAT_DIALOG_DATA, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatListModule, MatSelectionListChange } from '@angular/material/list';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, ErrorState, FixVersionList, Issue, Version, errorTranslationKey, isApiProblem, listVersions, setFixVersions } from 'ui';

/** The ticket whose versions to set. */
export interface FixVersionsDialogData {
  readonly issue: Issue;
}

/**
 * The versions a ticket may take: those of its project not archived, and
 * the archived ones it holds already.
 */
export function selectableVersions(all: readonly Version[], held: readonly string[]): Version[] {
  return all.filter((v) => v.status !== 'archived' || held.includes(v.id));
}

/**
 * Sets the versions a ticket is to be delivered in (L09-US06): several at
 * once, as in Jira (a fix and its backport), among its project's. Closes
 * with the versions saved.
 */
@Component({
  selector: 'app-fix-versions-dialog',
  imports: [ErrorState, MatButtonModule, MatDialogModule, MatListModule, MatProgressBarModule, TranslocoPipe],
  styleUrl: '../versions/versions-dialogs.scss',
  template: `
    <h2 mat-dialog-title>{{ 'issue.fixVersions.title' | transloco: { key: data.issue.key } }}</h2>
    <mat-dialog-content class="content">
      @if (errorKey(); as key) {
        <p class="message error" role="alert">{{ key | transloco }}</p>
      }
      @if (versions.error()) {
        <ui-error-state [error]="versions.error()" [headingLevel]="3" (retry)="versions.reload()" />
      } @else if (!versions.hasValue()) {
        <mat-progress-bar mode="indeterminate" [attr.aria-label]="'versions.loading' | transloco" />
      } @else if (choices().length === 0) {
        <p class="empty">{{ 'issue.fixVersions.none' | transloco }}</p>
      } @else {
        <mat-selection-list [attr.aria-label]="'issue.fixVersions.label' | transloco" (selectionChange)="toggle($event)">
          @for (version of choices(); track version.id) {
            <mat-list-option togglePosition="before" [value]="version.id" [selected]="chosen().includes(version.id)">
              {{ version.name }}
              @if (version.status !== 'unreleased') {
                <span class="note"> · {{ 'versions.phase.' + version.status | transloco }}</span>
              }
            </mat-list-option>
          }
        </mat-selection-list>
      }
    </mat-dialog-content>
    <mat-dialog-actions align="end">
      <button matButton type="button" mat-dialog-close>{{ 'dialog.cancel' | transloco }}</button>
      <button matButton="filled" type="button" class="save" [disabled]="saving() || !versions.hasValue()" (click)="save()">
        {{ 'issue.fixVersions.save' | transloco }}
      </button>
    </mat-dialog-actions>
  `,
})
export class FixVersionsDialog {
  protected readonly data = inject<FixVersionsDialogData>(MAT_DIALOG_DATA);
  private readonly api = inject(Api);
  private readonly dialogRef = inject<MatDialogRef<FixVersionsDialog, FixVersionList>>(MatDialogRef);

  private readonly held = this.data.issue.fixVersions.map((v) => v.id);
  protected readonly versions = resource({
    params: () => this.data.issue.project.id,
    loader: ({ params }) => this.api.invoke(listVersions, { id: params, archived: true }),
  });
  protected readonly choices = computed(() => (this.versions.hasValue() ? selectableVersions(this.versions.value().items, this.held) : []));
  protected readonly chosen = signal<string[]>(this.held);
  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  protected toggle(change: MatSelectionListChange): void {
    this.chosen.set(change.source.selectedOptions.selected.map((o) => o.value as string));
  }

  protected async save(): Promise<void> {
    this.saving.set(true);
    this.errorKey.set(null);
    try {
      const saved = await this.api.invoke(setFixVersions, { idOrKey: this.data.issue.key, body: { versionIds: this.chosen() } });
      this.dialogRef.close(saved);
    } catch (error) {
      this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
    } finally {
      this.saving.set(false);
    }
  }
}
