import { ComponentType } from '@angular/cdk/portal';
import { Component, inject, input, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatMenuModule } from '@angular/material/menu';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatSlideToggleModule } from '@angular/material/slide-toggle';
import { MatTableModule } from '@angular/material/table';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  ConfirmDialog,
  ConfirmDialogData,
  ErrorState,
  LocalDatePipe,
  StatusChip,
  Version,
  deleteVersion,
  errorTranslationKey,
  isApiProblem,
  listVersions,
  unreleaseVersion,
  updateVersion,
} from 'ui';

import { ReleaseDialog, ReleaseDialogData } from './release-dialog';
import { ReleaseNotesDialog, ReleaseNotesDialogData } from './release-notes-dialog';
import { VersionDialog, VersionDialogData } from './version-dialog';
import { donePercent, phaseCategory, versionPhase } from './version-model';

/**
 * The versions of a project (mockup 18, L09-US06): each with its status,
 * its release date and its progress; those with "Manage versions" create,
 * change, release, archive and delete them; everyone reads their release
 * notes. On the project's page and in the reports of its Scrum boards.
 */
@Component({
  selector: 'app-versions-card',
  imports: [
    ErrorState,
    LocalDatePipe,
    MatButtonModule,
    MatIconModule,
    MatMenuModule,
    MatProgressBarModule,
    MatSlideToggleModule,
    MatTableModule,
    StatusChip,
    TranslocoPipe,
  ],
  templateUrl: './versions-card.html',
  styleUrl: './versions-card.scss',
})
export class VersionsCard {
  readonly projectId = input.required<string>();

  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);

  protected readonly archived = signal(false);
  protected readonly versions = resource({
    params: () => ({ id: this.projectId(), archived: this.archived() }),
    loader: ({ params }) => this.api.invoke(listVersions, params),
  });
  /** Why the last action failed, as a translation key. */
  protected readonly message = signal<string | null>(null);
  protected readonly columns = ['name', 'status', 'date', 'progress', 'actions'];

  protected readonly phase = versionPhase;
  protected readonly category = (version: Version) => phaseCategory(versionPhase(version));
  protected readonly percent = donePercent;

  protected create(): void {
    this.open(VersionDialog, { projectId: this.projectId() } satisfies VersionDialogData);
  }

  protected edit(version: Version): void {
    this.open(VersionDialog, { projectId: this.projectId(), version } satisfies VersionDialogData);
  }

  protected release(version: Version): void {
    const versions = this.versions.hasValue() ? this.versions.value().items : [];
    this.open(ReleaseDialog, { version, versions } satisfies ReleaseDialogData);
  }

  protected notes(version: Version): void {
    this.dialog.open(ReleaseNotesDialog, { data: { version } satisfies ReleaseNotesDialogData, width: '640px' });
  }

  protected async unrelease(version: Version): Promise<void> {
    await this.act(() => this.api.invoke(unreleaseVersion, { id: version.id, 'If-Match': `"${version.version}"` }));
  }

  protected async archive(version: Version, archived: boolean): Promise<void> {
    await this.act(() => this.api.invoke(updateVersion, { id: version.id, 'If-Match': `"${version.version}"`, body: { archived } }));
  }

  protected async remove(version: Version): Promise<void> {
    const data: ConfirmDialogData = {
      titleKey: 'versions.delete.title',
      messageKey: 'versions.delete.message',
      confirmKey: 'versions.delete.confirm',
      params: { name: version.name, count: String(version.progress.total) },
    };
    const confirmed = await new Promise<boolean>((resolve) =>
      this.dialog
        .open(ConfirmDialog, { data })
        .afterClosed()
        .subscribe((answer?: boolean) => resolve(!!answer)),
    );
    if (!confirmed) return;
    await this.act(() => this.api.invoke(deleteVersion, { id: version.id, 'If-Match': `"${version.version}"` }));
  }

  /** Opens a dialog that saves a version, then reads the list again. */
  private open<T, D>(component: ComponentType<T>, data: D): void {
    this.message.set(null);
    this.dialog
      .open(component, { data, width: '480px' })
      .afterClosed()
      .subscribe((saved) => {
        if (saved) this.versions.reload();
      });
  }

  private async act(run: () => Promise<unknown>): Promise<void> {
    this.message.set(null);
    try {
      await run();
    } catch (error) {
      this.message.set(
        !isApiProblem(error) ? errorTranslationKey('unknown') : error.status === 412 ? 'versions.dialog.conflict' : error.translationKey,
      );
    } finally {
      this.versions.reload();
    }
  }
}
