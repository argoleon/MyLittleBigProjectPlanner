import { Component, DestroyRef, computed, inject, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatTableModule } from '@angular/material/table';
import { Router, RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, EmptyState, ErrorState, Import, InstantPipe, LocalNumberPipe, listImports, runImportAgain } from 'ui';

import { IMPORT_POLL_MS, againErrorKey, isRunning, reasonKey } from './imports';

/**
 * "Import" tab of the administration (specification §21, P01-US01): the
 * imports of the organization with what each did, and the way into the
 * assistant; a completed one can be run again (P01-US04).
 */
@Component({
  selector: 'app-imports-tab',
  imports: [
    EmptyState,
    ErrorState,
    InstantPipe,
    LocalNumberPipe,
    MatButtonModule,
    MatIconModule,
    MatProgressBarModule,
    MatTableModule,
    RouterLink,
    TranslocoPipe,
  ],
  templateUrl: './imports-tab.html',
  styleUrl: './imports-tab.scss',
})
export class ImportsTab {
  private readonly api = inject(Api);
  private readonly router = inject(Router);

  protected readonly columns = ['projects', 'state', 'tickets', 'when', 'result', 'actions'];
  protected readonly reasonKey = reasonKey;
  protected readonly busy = signal(false);
  protected readonly errorKey = signal<string | null>(null);
  protected readonly imports = resource({ loader: () => this.api.invoke(listImports) });
  protected readonly items = computed<readonly Import[]>(() => (this.imports.hasValue() ? this.imports.value().items : []));

  constructor() {
    const timer = setInterval(() => {
      if (this.items().some(isRunning)) this.imports.reload();
    }, IMPORT_POLL_MS);
    inject(DestroyRef).onDestroy(() => clearInterval(timer));
  }

  protected async again(item: Import): Promise<void> {
    if (this.busy()) return;
    this.busy.set(true);
    this.errorKey.set(null);
    try {
      const created = await this.api.invoke(runImportAgain, { id: item.id });
      await this.router.navigate(['/admin/import', created.import.id]);
    } catch (error) {
      this.errorKey.set(againErrorKey(error));
    } finally {
      this.busy.set(false);
    }
  }

  protected projectsOf(item: Import): string {
    return item.projects.map((project) => `${project.name} (${project.key})`).join(', ');
  }
}
