import { Component, DestroyRef, computed, inject, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatTableModule } from '@angular/material/table';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  ConfirmDialog,
  ConfirmDialogData,
  EmptyState,
  ErrorState,
  ExternalSource,
  InstantPipe,
  LocalNumberPipe,
  deleteExternalSource,
  errorTranslationKey,
  isApiProblem,
  listExternalSources,
  sendExternalSourceFile,
  syncExternalSource,
} from 'ui';

import { SourceDialog, SourceDialogData } from './source-dialog';
import { CSV_MAX_BYTES, SOURCES_POLL_MS, csvText, isWaiting, readingErrorKey, sourceReasonKey } from './sources';

interface Notice {
  readonly ok: boolean;
  readonly key: string;
  readonly params?: Record<string, string>;
}

/**
 * "Sources" tab of the administration (specification §5, P02-US05): the
 * lists of other systems that feed fields, how their last reading went, and
 * what an admin does with them: add, change, read now or send a file, delete.
 */
@Component({
  selector: 'app-sources-tab',
  imports: [
    EmptyState,
    ErrorState,
    InstantPipe,
    LocalNumberPipe,
    MatButtonModule,
    MatIconModule,
    MatProgressBarModule,
    MatTableModule,
    TranslocoPipe,
  ],
  templateUrl: './sources-tab.html',
  styleUrl: './sources-tab.scss',
})
export class SourcesTab {
  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);

  protected readonly columns = ['name', 'values', 'state', 'actions'];
  protected readonly reasonKey = sourceReasonKey;
  protected readonly isWaiting = isWaiting;
  protected readonly busy = signal(false);
  protected readonly notice = signal<Notice | null>(null);
  protected readonly sources = resource({ loader: () => this.api.invoke(listExternalSources) });
  protected readonly items = computed<readonly ExternalSource[]>(() => (this.sources.hasValue() ? this.sources.value().items : []));

  constructor() {
    const timer = setInterval(() => {
      if (this.items().some((s) => s.pending)) this.sources.reload();
    }, SOURCES_POLL_MS);
    inject(DestroyRef).onDestroy(() => clearInterval(timer));
  }

  protected edit(source?: ExternalSource): void {
    this.dialog
      .open<SourceDialog, SourceDialogData, ExternalSource>(SourceDialog, {
        data: { source },
        width: 'min(640px, 100vw)',
        maxWidth: '100vw',
        autoFocus: 'first-tabbable',
      })
      .afterClosed()
      .subscribe((saved) => {
        if (saved) this.notice.set({ ok: true, key: 'sources.saved', params: { name: saved.name } });
        // A source added whose file was refused stays, even if the dialog was given up.
        this.sources.reload();
      });
  }

  protected sync(source: ExternalSource): Promise<void> {
    return this.run(() => this.api.invoke(syncExternalSource, { id: source.id }), {
      ok: true,
      key: 'sources.syncAsked',
      params: { name: source.name },
    });
  }

  protected async send(source: ExternalSource, input: HTMLInputElement): Promise<void> {
    const file = input.files?.[0];
    if (!file) return;
    if (file.size > CSV_MAX_BYTES) {
      this.notice.set({ ok: false, key: sourceReasonKey('too_long') });
    } else {
      const content = await csvText(file);
      await this.run(() => this.api.invoke(sendExternalSourceFile, { id: source.id, body: { content } }), {
        ok: true,
        key: 'sources.fileRead',
        params: { name: source.name },
      });
    }
    // The same file can be chosen again once corrected.
    input.value = '';
  }

  protected remove(source: ExternalSource): void {
    const data: ConfirmDialogData = {
      titleKey: 'sources.delete.title',
      messageKey: 'sources.delete.message',
      confirmKey: 'sources.delete.confirm',
      params: { name: source.name },
    };
    this.dialog
      .open<ConfirmDialog, ConfirmDialogData, boolean>(ConfirmDialog, { data, width: 'min(480px, 100vw)' })
      .afterClosed()
      .subscribe((confirmed) => {
        if (!confirmed) return;
        void this.run(() => this.api.invoke(deleteExternalSource, { id: source.id, 'If-Match': `"${source.version}"` }), {
          ok: true,
          key: 'sources.deleted',
          params: { name: source.name },
        });
      });
  }

  private async run(action: () => Promise<unknown>, done: Notice): Promise<void> {
    if (this.busy()) return;
    this.busy.set(true);
    this.notice.set(null);
    try {
      await action();
      this.notice.set(done);
    } catch (error) {
      const key = readingErrorKey(error) ?? (isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
      this.notice.set({ ok: false, key });
    } finally {
      this.busy.set(false);
      this.sources.reload();
    }
  }
}
