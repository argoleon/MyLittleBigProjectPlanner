import { Component, computed, inject, resource, signal } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { MatButtonModule } from '@angular/material/button';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatSelectChange, MatSelectModule } from '@angular/material/select';
import { RouterLink } from '@angular/router';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import {
  Api,
  EmptyState,
  ErrorState,
  LoadingState,
  Realtime,
  addGadget,
  createDashboard,
  errorTranslationKey,
  getDashboard,
  isApiProblem,
  listDashboards,
  pickedFromList,
  setHomeDashboard,
} from 'ui';
import { Subject, debounceTime } from 'rxjs';

import { DashboardGrid } from '../dashboards/dashboard-grid';
import { ifMatch } from '../dashboards/dashboard-layout';
import { selectorGroups, sharingLine } from '../dashboards/dashboard-sharing';
import { gadgetRefresh } from '../dashboards/gadget-refresh';

/** Quiet time after a burst of changes to the dashboards before they are read again. */
export const RELOAD_DELAY_MS = 500;

/**
 * The home page (L18-US03): the dashboard the member chose, read only, its
 * gadgets up to date; it is changed on the dashboards page, one link away.
 * Without one (none chosen, deleted, no longer shared with them), the page
 * offers to choose among those they see, or to create one with their
 * tickets in one step. The grid and its gadgets load once needed only: a
 * first visit does not wait for them.
 */
@Component({
  selector: 'app-home-page',
  imports: [
    DashboardGrid,
    EmptyState,
    ErrorState,
    LoadingState,
    MatButtonModule,
    MatFormFieldModule,
    MatIconModule,
    MatSelectModule,
    RouterLink,
    TranslocoPipe,
  ],
  templateUrl: './home-page.html',
  styleUrl: './home-page.scss',
})
export class HomePage {
  private readonly api = inject(Api);
  private readonly transloco = inject(TranslocoService);

  protected readonly list = resource({ loader: () => this.api.invoke(listDashboards, {}) });
  protected readonly homeId = computed(() => (this.list.hasValue() ? this.list.value().homeId : null));
  protected readonly groups = computed(() => (this.list.hasValue() ? selectorGroups(this.list.value().items) : []));
  protected readonly dashboard = resource({
    params: () => this.homeId() ?? undefined,
    loader: ({ params }) => this.api.invoke(getDashboard, { id: params }),
  });
  /** Whose dashboard it is and whom it is shared with. */
  protected readonly sharing = computed(() =>
    this.dashboard.hasValue() ? sharingLine(this.dashboard.value(), (key, params) => this.transloco.translate<string>(key, params)) : '',
  );
  protected readonly refresh = gadgetRefresh();
  protected readonly saving = signal(false);
  /** Why the last choice was not saved. */
  protected readonly notice = signal<string | null>(null);
  /** The same for a retry: one home page is created. */
  private readonly creationKey = crypto.randomUUID();

  constructor() {
    const changed = new Subject<void>();
    inject(Realtime)
      .events.pipe(takeUntilDestroyed())
      .subscribe((event) => {
        if (event.type === 'resync' || event.type === 'dashboard') changed.next();
      });
    changed.pipe(debounceTime(RELOAD_DELAY_MS), takeUntilDestroyed()).subscribe(() => this.readAgain());
  }

  /** Reads the dashboards again: the one shown may be changed, gone or no longer shared. */
  protected readAgain(): void {
    this.list.reload();
    this.dashboard.reload();
  }

  /** The dashboard chosen in the selector: only in its open list (RGAA 7.4). */
  protected async choose(change: MatSelectChange<string | null>): Promise<void> {
    if (!pickedFromList(change, this.homeId())) return;
    await this.save(() => this.api.invoke(setHomeDashboard, { body: { dashboardId: change.value } }));
    // Refused: the selector goes back to the one shown.
    if (this.notice()) change.source.value = this.homeId();
  }

  /** A new dashboard with the member's tickets, as their home page. */
  protected create(): Promise<void> {
    return this.save(async () => {
      const name = this.transloco.translate<string>('home.create.name');
      const created = await this.api.invoke(createDashboard, { 'Idempotency-Key': this.creationKey, body: { name } });
      // Chosen first: whatever happens next, trying again does not add the gadget twice.
      await this.api.invoke(setHomeDashboard, { body: { dashboardId: created.id } });
      await this.api.invoke(addGadget, { id: created.id, 'If-Match': ifMatch(created.version), body: { kind: 'my_tickets' } });
    });
  }

  private async save(write: () => Promise<unknown>): Promise<void> {
    if (this.saving()) return;
    this.saving.set(true);
    this.notice.set(null);
    try {
      await write();
    } catch (error) {
      this.notice.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
    } finally {
      this.saving.set(false);
      this.list.reload();
    }
  }
}
