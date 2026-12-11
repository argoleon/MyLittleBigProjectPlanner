import { CdkDrag, CdkDragDrop, CdkDragHandle, CdkDragPlaceholder, CdkDropList } from '@angular/cdk/drag-drop';
import { LiveAnnouncer } from '@angular/cdk/a11y';
import { Component, ElementRef, Injector, afterNextRender, inject, input, output } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDividerModule } from '@angular/material/divider';
import { MatIconModule } from '@angular/material/icon';
import { MatMenuModule } from '@angular/material/menu';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import { Gadget } from 'ui';

import { BurndownGadget } from './burndown-gadget';
import { ChartGadget } from './chart-gadget';
import { CounterGadget } from './counter-gadget';
import { ChartSettings, HeatmapSettings, ListSettings, QuerySource, Resize, canResize, compact, kindInfo } from './dashboard-layout';
import { FilterResultsGadget } from './filter-results-gadget';
import { MyTicketsGadget } from './my-tickets-gadget';
import { WorkloadHeatmapGadget } from './workload-heatmap-gadget';

/** A gadget moved from one place of the order to another. */
export interface GadgetMove {
  readonly from: number;
  readonly to: number;
}

/** A gadget resized. */
export interface GadgetResize {
  readonly index: number;
  readonly by: Resize;
}

const WIDER: Resize = { columns: 1, rows: 0 };
const NARROWER: Resize = { columns: -1, rows: 0 };
const TALLER: Resize = { columns: 0, rows: 1 };
const SHORTER: Resize = { columns: 0, rows: -1 };

/**
 * The gadgets of a dashboard (L14-US01), flowing in a grid of four columns
 * in their order, each spanning its columns and rows. Its owner moves them
 * by dragging their handle, or from each gadget's menu with the keyboard,
 * which also resizes and removes them; every change is announced.
 */
@Component({
  selector: 'app-dashboard-grid',
  imports: [
    BurndownGadget,
    CdkDrag,
    CdkDragHandle,
    CdkDragPlaceholder,
    CdkDropList,
    ChartGadget,
    CounterGadget,
    FilterResultsGadget,
    MatButtonModule,
    MatDividerModule,
    MatIconModule,
    MatMenuModule,
    MyTicketsGadget,
    TranslocoPipe,
    WorkloadHeatmapGadget,
  ],
  templateUrl: './dashboard-grid.html',
  styleUrl: './dashboard-grid.scss',
})
export class DashboardGrid {
  readonly gadgets = input.required<readonly Gadget[]>();
  /** Whether the reader may move, resize and remove the gadgets. */
  readonly editable = input(false);
  /** Bumped when tickets changed elsewhere: the gadgets read them again. */
  readonly refresh = input(0);

  readonly moved = output<GadgetMove>();
  readonly resized = output<GadgetResize>();
  readonly remove = output<number>();
  /** The settings of the gadget at this index are to be changed. */
  readonly configure = output<number>();

  private readonly announcer = inject(LiveAnnouncer);
  private readonly transloco = inject(TranslocoService);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  private readonly injector = inject(Injector);

  protected readonly wider = WIDER;
  protected readonly narrower = NARROWER;
  protected readonly taller = TALLER;
  protected readonly shorter = SHORTER;
  protected readonly canResize = canResize;
  protected readonly compact = compact;

  protected configurable(gadget: Gadget): boolean {
    return kindInfo(gadget.kind)?.configurable ?? false;
  }

  /** The settings of a gadget, as its kind reads them. */
  protected listSettings(gadget: Gadget): ListSettings {
    return gadget.settings as unknown as ListSettings;
  }

  protected chartSettings(gadget: Gadget): ChartSettings {
    return gadget.settings as unknown as ChartSettings;
  }

  protected heatmapSettings(gadget: Gadget): HeatmapSettings {
    return gadget.settings as unknown as HeatmapSettings;
  }

  protected sourceOf(gadget: Gadget): QuerySource {
    return gadget.settings as QuerySource;
  }

  protected titleKey(gadget: Gadget): string {
    return kindInfo(gadget.kind)?.titleKey ?? 'dashboards.kinds.unknown.title';
  }

  protected titleOf(gadget: Gadget): string {
    return gadget.title ? gadget.title : this.transloco.translate<string>(this.titleKey(gadget));
  }

  protected dropped(event: CdkDragDrop<unknown>): void {
    if (event.previousIndex === event.currentIndex) return;
    const gadget = this.gadgets()[event.previousIndex];
    this.moved.emit({ from: event.previousIndex, to: event.currentIndex });
    this.announceMove(gadget, event.currentIndex);
  }

  protected move(gadget: Gadget, from: number, to: number): void {
    this.moved.emit({ from, to });
    this.announceMove(gadget, to);
    this.refocus(gadget.id);
  }

  protected resize(gadget: Gadget, index: number, by: Resize): void {
    this.resized.emit({ index, by });
    const width = Math.max(1, gadget.width + by.columns);
    const height = Math.max(1, gadget.height + by.rows);
    void this.announcer.announce(this.transloco.translate('dashboards.gadget.resizedTo', { title: this.titleOf(gadget), width, height }));
    this.refocus(gadget.id);
  }

  private announceMove(gadget: Gadget, to: number): void {
    const total = this.gadgets().length;
    void this.announcer.announce(
      this.transloco.translate('dashboards.gadget.movedTo', { title: this.titleOf(gadget), position: to + 1, total }),
    );
  }

  /** Focus back on the gadget's menu button once it is drawn in its new place. */
  private refocus(id: string): void {
    afterNextRender(
      () => this.host.nativeElement.querySelector<HTMLElement>(`[data-gadget="${id}"] .gadget-menu`)?.focus(),
      { injector: this.injector },
    );
  }
}
