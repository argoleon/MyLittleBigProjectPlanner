import { Component, computed, effect, inject, input, linkedSignal, resource, signal } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatMenuModule } from '@angular/material/menu';
import { MatSelectModule } from '@angular/material/select';
import { Router } from '@angular/router';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import {
  Api,
  ConfirmDialog,
  ConfirmDialogData,
  Dashboard,
  EmptyState,
  ErrorState,
  GadgetPlacement,
  LoadingState,
  Realtime,
  addGadget,
  createDashboard,
  deleteDashboard,
  errorTranslationKey,
  getDashboard,
  isApiProblem,
  listDashboards,
  removeGadget,
  setLastViewedDashboard,
  updateDashboard,
  updateGadget,
} from 'ui';
import { debounceTime, filter, firstValueFrom } from 'rxjs';

import { DashboardGrid, GadgetMove, GadgetResize } from './dashboard-grid';
import { MAX_GADGETS, ifMatch, kindInfo, moved, placements, resized, sameLayout, shown } from './dashboard-layout';
import { DashboardNameDialog, DashboardNameDialogData } from './dashboard-name-dialog';
import { GadgetCatalogDialog } from './gadget-catalog-dialog';
import { GadgetSettingsDialog, GadgetSettingsDialogData, GadgetSettingsResult } from './gadget-settings-dialog';

/** Quiet time after a burst of ticket changes before the gadgets read them again. */
export const REFRESH_DELAY_MS = 2000;

/**
 * The dashboards of the member (L14-US01, mockup 25). `/dashboards` opens
 * the one they viewed last (else the first), `/dashboards/:id` the one
 * chosen in the selector. Its owner adds gadgets from the catalog, moves,
 * resizes and removes them, renames and deletes it.
 *
 * Writes go one after another, each with the version the last one
 * returned; a layout is shown at once and saved behind. A dashboard
 * changed elsewhere (another tab) is not overwritten: the page says so and
 * offers to read it again.
 *
 * Gadgets fed by a query (L14-US02) get their settings when added and from
 * their menu; when tickets change (real-time events), they read them again
 * once the burst of changes has ended, without reloading the page.
 */
@Component({
  selector: 'app-dashboards-page',
  imports: [
    DashboardGrid,
    EmptyState,
    ErrorState,
    LoadingState,
    MatButtonModule,
    MatFormFieldModule,
    MatIconModule,
    MatMenuModule,
    MatSelectModule,
    TranslocoPipe,
  ],
  templateUrl: './dashboards-page.html',
  styleUrl: './dashboards-page.scss',
})
export class DashboardsPage {
  /** `:id`: the dashboard chosen; none: the one to open first. */
  readonly id = input<string | undefined>();

  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);
  private readonly router = inject(Router);
  private readonly transloco = inject(TranslocoService);
  protected readonly maxGadgets = MAX_GADGETS;

  protected readonly list = resource({ loader: () => this.api.invoke(listDashboards, {}) });
  /** The dashboard shown: the one of the address, else the one to open first. */
  protected readonly selectedId = computed(() => this.id() ?? (this.list.hasValue() ? this.list.value().openingId : null) ?? null);
  protected readonly loaded = resource({
    params: () => this.selectedId() ?? undefined,
    loader: ({ params }) => this.api.invoke(getDashboard, { id: params }),
  });
  /** The dashboard as last saved. */
  protected readonly saved = linkedSignal<Dashboard | null>(() => (this.loaded.hasValue() ? this.loaded.value() : null));
  /** The id of the dashboard shown: notifies only when another is shown. */
  private readonly savedId = computed(() => this.saved()?.id);
  /** A layout shown before it is saved; none once saved, or for another dashboard. */
  private readonly local = linkedSignal<string | undefined, GadgetPlacement[] | null>({
    source: this.savedId,
    computation: () => null,
  });
  protected readonly gadgets = computed(() => {
    const saved = this.saved();
    return saved ? shown(saved.gadgets, this.local()) : [];
  });
  protected readonly editable = computed(() => (this.saved()?.canEdit ?? false) && !this.conflict());

  /** The dashboard changed elsewhere: writes stop until it is read again. */
  protected readonly conflict = signal(false);
  /** Why the last change was not saved. */
  protected readonly notice = signal<string | null>(null);
  private readonly pending = signal(0);
  protected readonly saving = computed(() => this.pending() > 0);
  /** Bumped once tickets changed: the gadgets read them again. */
  protected readonly refresh = signal(0);
  private queue: Promise<unknown> = Promise.resolve();
  private recorded: string | null = null;

  constructor() {
    inject(Realtime)
      .events.pipe(
        filter((event) => event.type !== 'notifications'),
        debounceTime(REFRESH_DELAY_MS),
        takeUntilDestroyed(),
      )
      .subscribe(() => this.refresh.update((n) => n + 1));
    // The dashboard opened is the one to open first next time.
    effect(() => {
      const id = this.saved()?.id;
      if (!id || id === this.recorded) return;
      this.recorded = id;
      this.api.invoke(setLastViewedDashboard, { body: { dashboardId: id } }).catch(() => undefined);
    });
  }

  /** Opens the dashboard `id`. */
  protected open(id: string): void {
    void this.router.navigate(['/dashboards', id]);
  }

  /** Reads the dashboard again, after a conflict. */
  protected reload(): void {
    this.conflict.set(false);
    this.notice.set(null);
    this.local.set(null);
    this.loaded.reload();
  }

  protected move(change: GadgetMove): void {
    this.local.set(placements(moved(this.gadgets(), change.from, change.to)));
    void this.saveLayout();
  }

  protected resize(change: GadgetResize): void {
    const gadgets = [...this.gadgets()];
    gadgets[change.index] = resized(gadgets[change.index], change.by);
    this.local.set(placements(gadgets));
    void this.saveLayout();
  }

  protected async addGadget(): Promise<void> {
    const kind = await firstValueFrom(
      this.dialog.open<GadgetCatalogDialog, void, string>(GadgetCatalogDialog, { width: 'min(560px, 100vw)' }).afterClosed(),
    );
    if (!kind) return;
    if (!kindInfo(kind)?.configurable) {
      await this.write((saved) => this.api.invoke(addGadget, { id: saved.id, 'If-Match': ifMatch(saved.version), body: { kind } }));
      return;
    }
    this.openSettings({
      kind,
      title: null,
      settings: null,
      save: async ({ title, settings }: GadgetSettingsResult) => {
        await this.write(
          (saved) => this.api.invoke(addGadget, { id: saved.id, 'If-Match': ifMatch(saved.version), body: { kind, title, settings } }),
          true,
        );
      },
    });
  }

  /** Changes the settings of the gadget at `index`. */
  protected configure(index: number): void {
    const gadget = this.gadgets()[index];
    if (!gadget) return;
    this.openSettings({
      kind: gadget.kind,
      title: gadget.title,
      settings: gadget.settings as Record<string, unknown>,
      save: async ({ title, settings }: GadgetSettingsResult) => {
        await this.write((saved) => {
          const current = saved.gadgets.find((g) => g.id === gadget.id) ?? gadget;
          return this.api.invoke(updateGadget, {
            id: saved.id,
            gadgetId: gadget.id,
            'If-Match': ifMatch(saved.version),
            body: { title, settings, width: current.width, height: current.height },
          });
        }, true);
      },
    });
  }

  private openSettings(data: GadgetSettingsDialogData): void {
    this.dialog.open<GadgetSettingsDialog, GadgetSettingsDialogData, boolean>(GadgetSettingsDialog, {
      data,
      width: 'min(640px, 100vw)',
      autoFocus: 'first-tabbable',
    });
  }

  protected async removeGadget(index: number): Promise<void> {
    const gadget = this.gadgets()[index];
    if (!gadget) return;
    const title = gadget.title ? gadget.title : this.transloco.translate<string>(kindInfo(gadget.kind)?.titleKey ?? 'dashboards.kinds.unknown.title');
    const data: ConfirmDialogData = {
      titleKey: 'dashboards.removeGadget.title',
      messageKey: 'dashboards.removeGadget.message',
      confirmKey: 'dashboards.removeGadget.confirm',
      params: { title },
    };
    const yes = await firstValueFrom(this.dialog.open<ConfirmDialog, ConfirmDialogData, boolean>(ConfirmDialog, { data }).afterClosed());
    if (!yes) return;
    await this.write((saved) =>
      this.api.invoke(removeGadget, { id: saved.id, gadgetId: gadget.id, 'If-Match': ifMatch(saved.version) }),
    );
  }

  protected create(): void {
    const idempotencyKey = crypto.randomUUID();
    let created: Dashboard | undefined;
    const data: DashboardNameDialogData = {
      titleKey: 'dashboards.create.title',
      submitKey: 'dashboards.create.submit',
      name: '',
      save: async (name) => {
        created = await this.api.invoke(createDashboard, { 'Idempotency-Key': idempotencyKey, body: { name } });
      },
    };
    this.dialog
      .open<DashboardNameDialog, DashboardNameDialogData, boolean>(DashboardNameDialog, { data, autoFocus: 'first-tabbable' })
      .afterClosed()
      .subscribe(() => {
        if (!created) return;
        this.list.reload();
        this.open(created.id);
      });
  }

  protected rename(): void {
    const current = this.saved();
    if (!current) return;
    const data: DashboardNameDialogData = {
      titleKey: 'dashboards.rename.title',
      submitKey: 'dashboards.rename.submit',
      name: current.name,
      save: async (name) => {
        await this.write(
          (saved) =>
            this.api.invoke(updateDashboard, {
              id: saved.id,
              'If-Match': ifMatch(saved.version),
              body: { name, gadgets: placements(shown(saved.gadgets, this.local())) },
            }),
          true,
        );
        this.list.reload();
      },
    };
    this.dialog.open<DashboardNameDialog, DashboardNameDialogData, boolean>(DashboardNameDialog, { data, autoFocus: 'first-tabbable' });
  }

  protected async delete(): Promise<void> {
    const current = this.saved();
    if (!current) return;
    const data: ConfirmDialogData = {
      titleKey: 'dashboards.delete.title',
      messageKey: 'dashboards.delete.message',
      confirmKey: 'dashboards.delete.confirm',
      params: { name: current.name },
    };
    const yes = await firstValueFrom(this.dialog.open<ConfirmDialog, ConfirmDialogData, boolean>(ConfirmDialog, { data }).afterClosed());
    if (!yes) return;
    // After the writes in progress, with the version they leave.
    await this.queue;
    const saved = this.saved();
    if (!saved) return;
    try {
      await this.api.invoke(deleteDashboard, { id: saved.id, 'If-Match': ifMatch(saved.version) });
      this.list.reload();
      void this.router.navigate(['/dashboards']);
    } catch (error) {
      this.refused(error);
    }
  }

  /** Saves the layout shown, unless it is the saved one. */
  private saveLayout(): Promise<boolean> {
    return this.write(async (saved) => {
      const layout = placements(shown(saved.gadgets, this.local()));
      if (sameLayout(layout, placements(saved.gadgets))) return saved;
      return this.api.invoke(updateDashboard, {
        id: saved.id,
        'If-Match': ifMatch(saved.version),
        body: { name: saved.name, gadgets: layout },
      });
    });
  }

  /**
   * Runs `op` after the writes before it, on the dashboard they left; says
   * whether it was saved. A refusal is shown on the page, or thrown to the
   * caller when `rethrow` (a dialog shows it; a conflict is shown on both).
   */
  private write(op: (saved: Dashboard) => Promise<Dashboard>, rethrow = false): Promise<boolean> {
    this.pending.update((n) => n + 1);
    const run = this.queue.then(async () => {
      try {
        const saved = this.saved();
        if (!saved || this.conflict()) return false;
        const next = await op(saved);
        this.saved.set(next);
        const local = this.local();
        if (local && sameLayout(placements(shown(next.gadgets, local)), placements(next.gadgets))) this.local.set(null);
        this.notice.set(null);
        return true;
      } catch (error) {
        this.local.set(null);
        // A dialog shows its own refusals; a conflict stops the page's writes.
        if (!rethrow || (isApiProblem(error) && error.status === 412)) this.refused(error);
        if (rethrow) throw error;
        return false;
      } finally {
        this.pending.update((n) => n - 1);
      }
    });
    this.queue = run.catch(() => undefined);
    return run;
  }

  private refused(error: unknown): void {
    if (isApiProblem(error) && error.status === 412) this.conflict.set(true);
    else this.notice.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
  }
}
