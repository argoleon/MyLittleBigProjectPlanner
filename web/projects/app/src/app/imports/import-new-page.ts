import { Component, ElementRef, Injector, afterNextRender, computed, inject, resource, signal, viewChild } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatCheckboxModule } from '@angular/material/checkbox';
import { MatDialog } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { Router, RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  ConfirmDialog,
  ConfirmDialogData,
  EmptyState,
  ErrorState,
  ImportConnection,
  ImportSourceProject,
  ImportSourceProjects,
  createImport,
  deleteImportConnection,
  errorTranslationKey,
  isApiProblem,
  listImportConnections,
  listImportSourceProjects,
} from 'ui';

import { ConnectionDialog, ConnectionDialogData } from './connection-dialog';
import { ImportSteps } from './import-steps';
import { IMPORT_PROJECTS_MAX, reasonKey, systemName } from './imports';

/**
 * The first two steps of the import assistant (specification §21,
 * P01-US01): the connection to read from, tested by reading its projects,
 * then the projects to import. The import is then created, and goes on on
 * its own page.
 */
@Component({
  selector: 'app-import-new-page',
  imports: [
    EmptyState,
    ErrorState,
    ImportSteps,
    MatButtonModule,
    MatCheckboxModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatProgressBarModule,
    RouterLink,
    TranslocoPipe,
  ],
  templateUrl: './import-new-page.html',
  styleUrl: './import-page.scss',
})
export class ImportNewPage {
  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);
  private readonly router = inject(Router);
  private readonly injector = inject(Injector);
  private readonly heading = viewChild.required<ElementRef<HTMLElement>>('heading');

  protected readonly max = IMPORT_PROJECTS_MAX;
  protected readonly systemName = systemName;
  protected readonly connections = resource({ loader: () => this.api.invoke(listImportConnections) });
  protected readonly errorKey = signal<string | null>(null);
  /** The connection being tested. */
  protected readonly testing = signal<string | null>(null);

  protected readonly connection = signal<ImportConnection | null>(null);
  protected readonly source = signal<ImportSourceProjects | null>(null);
  protected readonly filter = signal('');
  protected readonly chosen = signal<ReadonlyMap<string, ImportSourceProject>>(new Map());
  protected readonly creating = signal(false);
  private idempotencyKey = crypto.randomUUID();

  protected readonly shown = computed(() => {
    const words = this.filter().trim().toLocaleLowerCase();
    return (this.source()?.items ?? []).filter((p) => `${p.key} ${p.name}`.toLocaleLowerCase().includes(words));
  });

  protected edit(connection?: ImportConnection): void {
    this.dialog
      .open<ConnectionDialog, ConnectionDialogData, ImportConnection>(ConnectionDialog, {
        data: { connection },
        width: 'min(560px, 100vw)',
        autoFocus: 'first-tabbable',
      })
      .afterClosed()
      .subscribe((saved) => {
        if (!saved) return;
        this.connections.reload();
        void this.connect(saved);
      });
  }

  protected remove(connection: ImportConnection): void {
    const data: ConfirmDialogData = {
      titleKey: 'imports.connection.delete.title',
      messageKey: 'imports.connection.delete.message',
      confirmKey: 'imports.connection.delete.confirm',
      params: { name: connection.name },
    };
    this.dialog
      .open<ConfirmDialog, ConfirmDialogData, boolean>(ConfirmDialog, { data, width: 'min(480px, 100vw)' })
      .afterClosed()
      .subscribe(async (confirmed) => {
        if (!confirmed) return;
        this.errorKey.set(null);
        try {
          await this.api.invoke(deleteImportConnection, { id: connection.id, 'If-Match': `"${connection.version}"` });
        } catch (error) {
          this.errorKey.set(messageOf(error));
        }
        this.connections.reload();
      });
  }

  /** Tests `connection` by reading its projects, to choose from. */
  protected async connect(connection: ImportConnection): Promise<void> {
    if (this.testing()) return;
    this.testing.set(connection.id);
    this.errorKey.set(null);
    try {
      const source = await this.api.invoke(listImportSourceProjects, { id: connection.id });
      this.connection.set(connection);
      this.chosen.set(new Map());
      this.filter.set('');
      this.source.set(source);
      this.focusHeading();
    } catch (error) {
      this.errorKey.set(messageOf(error));
    } finally {
      this.testing.set(null);
    }
  }

  protected back(): void {
    this.source.set(null);
    this.errorKey.set(null);
    this.focusHeading();
  }

  protected toggle(project: ImportSourceProject, checked: boolean): void {
    this.chosen.update((chosen) => {
      const next = new Map(chosen);
      if (checked) next.set(project.id, project);
      else next.delete(project.id);
      return next;
    });
    // Another body is another import.
    this.idempotencyKey = crypto.randomUUID();
  }

  protected async create(): Promise<void> {
    const connection = this.connection();
    if (!connection || this.creating() || this.chosen().size === 0) return;
    this.creating.set(true);
    this.errorKey.set(null);
    try {
      const created = await this.api.invoke(createImport, {
        'Idempotency-Key': this.idempotencyKey,
        body: { connectionId: connection.id, projects: [...this.chosen().values()] },
      });
      await this.router.navigate(['/admin/import', created.import.id], { replaceUrl: true });
    } catch (error) {
      this.errorKey.set(messageOf(error));
    } finally {
      this.creating.set(false);
    }
  }

  /** The step changed under the focused button: read on from its title. */
  private focusHeading(): void {
    afterNextRender(() => this.heading().nativeElement.focus(), { injector: this.injector });
  }
}

/** The reason a source gave, else the message of the problem. */
function messageOf(error: unknown): string {
  if (!isApiProblem(error)) return errorTranslationKey('unknown');
  const reason = error.code === 'import.source_unreachable' ? error.fieldErrors[0]?.code : undefined;
  return reason ? reasonKey(reason) : error.translationKey;
}
