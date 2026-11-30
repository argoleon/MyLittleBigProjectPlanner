import { Clipboard } from '@angular/cdk/clipboard';
import { Component, inject, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatButtonToggleModule } from '@angular/material/button-toggle';
import { MAT_DIALOG_DATA, MatDialogModule } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import { Api, ErrorState, Version, getReleaseNotes } from 'ui';

/** The version whose release notes to show. */
export interface ReleaseNotesDialogData {
  readonly version: Version;
}

/** The languages release notes come in. */
export const NOTES_LANGUAGES = ['fr', 'en'] as const;
export type NotesLanguage = (typeof NOTES_LANGUAGES)[number];

/**
 * The release notes of a version (mockup 18, L09-US06): its done tickets
 * grouped by type, in the language chosen (the reader's first), and its
 * tickets not done apart; copied as Markdown to paste elsewhere.
 */
@Component({
  selector: 'app-release-notes-dialog',
  imports: [ErrorState, MatButtonModule, MatButtonToggleModule, MatDialogModule, MatIconModule, MatProgressBarModule, TranslocoPipe],
  styleUrl: './versions-dialogs.scss',
  templateUrl: './release-notes-dialog.html',
})
export class ReleaseNotesDialog {
  protected readonly data = inject<ReleaseNotesDialogData>(MAT_DIALOG_DATA);
  private readonly api = inject(Api);
  private readonly clipboard = inject(Clipboard);
  private readonly transloco = inject(TranslocoService);

  protected readonly languages = NOTES_LANGUAGES;
  protected readonly language = signal<NotesLanguage>(this.transloco.getActiveLang() === 'en' ? 'en' : 'fr');
  protected readonly notes = resource({
    params: () => ({ id: this.data.version.id, language: this.language() }),
    loader: ({ params }) => this.api.invoke(getReleaseNotes, params),
  });
  /** Whether the Markdown was just copied. */
  protected readonly copied = signal(false);

  protected copy(): void {
    if (!this.notes.hasValue()) return;
    this.copied.set(this.clipboard.copy(this.notes.value().markdown));
  }

  protected choose(language: NotesLanguage): void {
    this.copied.set(false);
    this.language.set(language);
  }
}
