import { Component, inject, signal } from '@angular/core';
import { FormControl, FormGroup, ReactiveFormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { provideNativeDateAdapter } from '@angular/material/core';
import { MatDatepickerModule } from '@angular/material/datepicker';
import { MAT_DIALOG_DATA, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { MatRadioModule } from '@angular/material/radio';
import { MatSelectModule } from '@angular/material/select';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, Version, errorTranslationKey, fromLocalDate, isApiProblem, releaseVersion, toLocalDate } from 'ui';

import { openTickets, releaseTargets } from './version-model';

/** The version to release, and the project's others. */
export interface ReleaseDialogData {
  readonly version: Version;
  readonly versions: readonly Version[];
  /** Today, as a local date: the release date proposed. */
  readonly today?: string;
}

/**
 * Releases a version (L09-US06): on a date (today by default); its open
 * tickets go to another unreleased version of the project (the next one
 * proposed), or stay in it. Closes with the released version.
 */
@Component({
  selector: 'app-release-dialog',
  imports: [
    MatButtonModule,
    MatDatepickerModule,
    MatDialogModule,
    MatFormFieldModule,
    MatInputModule,
    MatRadioModule,
    MatSelectModule,
    ReactiveFormsModule,
    TranslocoPipe,
  ],
  providers: [provideNativeDateAdapter()],
  styleUrl: './versions-dialogs.scss',
  templateUrl: './release-dialog.html',
})
export class ReleaseDialog {
  protected readonly data = inject<ReleaseDialogData>(MAT_DIALOG_DATA);
  private readonly api = inject(Api);
  private readonly dialogRef = inject<MatDialogRef<ReleaseDialog, Version>>(MatDialogRef);

  protected readonly open = openTickets(this.data.version);
  protected readonly targets = releaseTargets(this.data.version, this.data.versions);
  protected readonly form = new FormGroup({
    releaseDate: new FormControl<Date | null>(fromLocalDate(this.data.today ?? toLocalDate(new Date()))),
    move: new FormControl<'version' | 'keep'>(this.open > 0 && this.targets.length > 0 ? 'version' : 'keep', { nonNullable: true }),
    target: new FormControl<string | null>(this.targets[0]?.id ?? null),
  });
  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  protected async release(): Promise<void> {
    const { releaseDate, move, target } = this.form.getRawValue();
    this.saving.set(true);
    this.errorKey.set(null);
    const version = this.data.version;
    try {
      const released = await this.api.invoke(releaseVersion, {
        id: version.id,
        'If-Match': `"${version.version}"`,
        body: {
          releaseDate: releaseDate ? toLocalDate(releaseDate) : undefined,
          moveTo: this.open > 0 && move === 'version' && target ? target : undefined,
        },
      });
      this.dialogRef.close(released);
    } catch (error) {
      this.errorKey.set(
        !isApiProblem(error) ? errorTranslationKey('unknown') : error.status === 412 ? 'versions.dialog.conflict' : error.translationKey,
      );
    } finally {
      this.saving.set(false);
    }
  }
}
