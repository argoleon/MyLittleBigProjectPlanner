import { Component, DestroyRef, computed, inject, resource } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatTableModule } from '@angular/material/table';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, EmptyState, ErrorState, Import, InstantPipe, LocalNumberPipe, listImports } from 'ui';

import { IMPORT_POLL_MS, isRunning } from './imports';

/**
 * "Import" tab of the administration (specification §21, P01-US01): the
 * imports of the organization, and the way into the assistant.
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

  protected readonly columns = ['projects', 'state', 'tickets', 'when'];
  protected readonly imports = resource({ loader: () => this.api.invoke(listImports) });
  protected readonly items = computed<readonly Import[]>(() => (this.imports.hasValue() ? this.imports.value().items : []));

  constructor() {
    const timer = setInterval(() => {
      if (this.items().some(isRunning)) this.imports.reload();
    }, IMPORT_POLL_MS);
    inject(DestroyRef).onDestroy(() => clearInterval(timer));
  }

  protected projectsOf(item: Import): string {
    return item.projects.map((project) => `${project.name} (${project.key})`).join(', ');
  }
}
