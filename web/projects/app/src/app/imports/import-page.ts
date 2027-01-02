import { Component, DestroyRef, ElementRef, Injector, afterNextRender, computed, inject, input, resource, signal, viewChild } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { Router, RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  ConfirmDialog,
  ConfirmDialogData,
  ErrorState,
  ImportDetail,
  LocalNumberPipe,
  deleteImport,
  errorTranslationKey,
  getImport,
  InstantPipe,
  isApiProblem,
  resumeImport,
  runImportAgain,
  startImport,
} from 'ui';

import { ImportMappingStep } from './import-mapping';
import { ImportReportView } from './import-report';
import { ImportSteps } from './import-steps';
import { IMPORT_POLL_MS, againErrorKey, canGiveUp, isRunning, reasonKey, stepOf } from './imports';

/** What the page shows of an import. */
type View = 'progress' | 'stopped' | 'mapping' | 'checked' | 'completed';

/**
 * An import (specification §21, P01-US01), from its reading to its report:
 * what the worker is doing, the mapping, the dry run, the start, and where
 * it stopped. Completed, it can be run again for what changed since
 * (P01-US04). It lives on the server: the page can be left and found again.
 */
@Component({
  selector: 'app-import-page',
  imports: [
    ErrorState,
    ImportMappingStep,
    ImportReportView,
    ImportSteps,
    InstantPipe,
    LocalNumberPipe,
    MatButtonModule,
    MatProgressBarModule,
    RouterLink,
    TranslocoPipe,
  ],
  templateUrl: './import-page.html',
  styleUrl: './import-page.scss',
})
export class ImportPage {
  /** Of the route. */
  readonly id = input.required<string>();

  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);
  private readonly router = inject(Router);
  private readonly injector = inject(Injector);
  private readonly heading = viewChild<ElementRef<HTMLElement>>('heading');

  protected readonly loaded = resource({
    params: () => this.id(),
    loader: ({ params }) => this.api.invoke(getImport, { id: params }),
  });
  protected readonly detail = computed(() => (this.loaded.hasValue() ? this.loaded.value() : null));
  /** The admin goes back to the mapping of an import already checked, or stopped. */
  private readonly remapping = signal(false);
  protected readonly busy = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  protected readonly view = computed<View>(() => {
    const item = this.detail()?.import;
    if (!item || isRunning(item)) return 'progress';
    if (item.canMap && (this.remapping() || (item.state === 'mapping' && !item.failure))) return 'mapping';
    if (item.failure) return 'stopped';
    return item.state === 'completed' ? 'completed' : 'checked';
  });
  protected readonly step = computed(() => {
    const item = this.detail()?.import;
    if (!item) return 'projects';
    return this.view() === 'mapping' ? 'mapping' : stepOf(item.state);
  });
  protected readonly titleKey = computed(() => {
    const view = this.view();
    return view === 'progress' ? `imports.progress.${this.detail()?.import.state}` : `imports.title.${view}`;
  });
  protected readonly canGiveUp = computed(() => {
    const item = this.detail()?.import;
    return !!item && canGiveUp(item);
  });
  protected readonly reasonKey = computed(() => reasonKey(this.detail()?.import.failure ?? ''));
  /** Percentage done; none until the source said how many tickets there are. */
  protected readonly percent = computed(() => {
    const item = this.detail()?.import;
    return item?.totalCount ? Math.min(100, (item.doneCount / item.totalCount) * 100) : null;
  });
  /** Since when the source is read, for an import run again. */
  protected readonly since = computed(() => {
    const dates = this.detail()?.import.projects.flatMap((p) => p.since ?? []) ?? [];
    return dates.sort()[0] ?? null;
  });
  protected readonly names = computed(() => this.detail()?.import.projects.map((p) => p.name).join(', ') ?? '');

  constructor() {
    const timer = setInterval(() => {
      const item = this.detail()?.import;
      if (item && isRunning(item) && !this.busy()) this.loaded.reload();
    }, IMPORT_POLL_MS);
    inject(DestroyRef).onDestroy(() => clearInterval(timer));
  }

  protected remap(): void {
    this.errorKey.set(null);
    this.remapping.set(true);
    this.focusHeading();
  }

  protected changed(detail: ImportDetail): void {
    this.remapping.set(false);
    this.loaded.set(detail);
    this.focusHeading();
  }

  protected start(): Promise<void> {
    return this.act((params) => this.api.invoke(startImport, params));
  }

  protected resume(): Promise<void> {
    return this.act((params) => this.api.invoke(resumeImport, params));
  }

  private async act(call: (params: { id: string; 'If-Match': string }) => Promise<ImportDetail>): Promise<void> {
    const item = this.detail()?.import;
    if (!item || this.busy()) return;
    this.busy.set(true);
    this.errorKey.set(null);
    try {
      this.changed(await call({ id: item.id, 'If-Match': `"${item.version}"` }));
    } catch (error) {
      this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
      // Another admin may have moved it on.
      this.loaded.reload();
    } finally {
      this.busy.set(false);
    }
  }

  /** Opens the import that brings what changed at the source since this one. */
  protected async again(): Promise<void> {
    const item = this.detail()?.import;
    if (!item || this.busy()) return;
    this.busy.set(true);
    this.errorKey.set(null);
    try {
      const created = await this.api.invoke(runImportAgain, { id: item.id });
      await this.router.navigate(['/admin/import', created.import.id]);
      this.focusHeading();
    } catch (error) {
      this.errorKey.set(againErrorKey(error));
    } finally {
      this.busy.set(false);
    }
  }

  protected giveUp(): void {
    const item = this.detail()?.import;
    if (!item) return;
    const data: ConfirmDialogData = {
      titleKey: 'imports.giveUp.title',
      messageKey: item.state === 'writing' ? 'imports.giveUp.messageWriting' : 'imports.giveUp.message',
      confirmKey: 'imports.giveUp.confirm',
    };
    this.dialog
      .open<ConfirmDialog, ConfirmDialogData, boolean>(ConfirmDialog, { data, width: 'min(480px, 100vw)' })
      .afterClosed()
      .subscribe(async (confirmed) => {
        if (!confirmed) return;
        try {
          // As it is now: the worker may have moved it while the dialog was open.
          await this.api.invoke(deleteImport, { id: item.id, 'If-Match': `"${this.detail()?.import.version ?? item.version}"` });
          await this.router.navigate(['/admin/import']);
        } catch (error) {
          this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
          this.loaded.reload();
        }
      });
  }

  /** What the admin did replaced the button under their focus: read on from the title. */
  private focusHeading(): void {
    afterNextRender(() => this.heading()?.nativeElement.focus(), { injector: this.injector });
  }
}
