import { Component, computed, inject, input, resource, signal, viewChild } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatTabsModule } from '@angular/material/tabs';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  AuthService,
  Avatar,
  ErrorState,
  LoadingState,
  Resource,
  ResourceKindChip,
  ResourceStateChip,
  TenantRole,
  getResource,
  resourceHolding,
} from 'ui';

import { AbsencesCard } from '../absences/absences-card';
import { MonthCalendar } from '../calendars/month-calendar';
import { CapacityCard } from '../capacity/capacity-card';
import { CapacityWeeks } from '../capacity/capacity-weeks';
import { ReplaceDialog, ReplaceDialogData, ReplaceDialogResult } from './replace-dialog';
import { ResourceSeries } from '../recurrence/resource-series';
import { ResourceAssignments } from './resource-assignments';
import { ResourceDialog, ResourceDialogData } from './resource-dialog';

/** Whether a member with `role` creates and changes resources. */
export function managesResources(role: TenantRole | undefined): boolean {
  return role === 'tenant_admin' || role === 'resource_manager';
}

/**
 * The page of a resource (mockup 20, L07-US01): its name, kind, job title,
 * account, status, site, weekly capacity (L07-US03) and month calendar
 * (L07-US04), its absences (L07-US05), which the person and the managers
 * declare, and its capacity over the next 4 weeks (L07-US06); on its
 * "Assignments" tab (`?tab=assignments`), its assignments by project
 * (L08-US05); on its "Recurring tasks" tab (`?tab=recurring`), the series
 * it takes part in (L11-US02). Resource managers replace a generic
 * resource with a person (L08-US08).
 */
@Component({
  selector: 'app-resource-page',
  imports: [
    AbsencesCard,
    Avatar,
    CapacityCard,
    CapacityWeeks,
    ErrorState,
    LoadingState,
    MatButtonModule,
    MatIconModule,
    MatTabsModule,
    MonthCalendar,
    ResourceAssignments,
    ResourceSeries,
    ResourceKindChip,
    ResourceStateChip,
    RouterLink,
    TranslocoPipe,
  ],
  templateUrl: './resource-page.html',
  styleUrl: './resource-page.scss',
})
export class ResourcePage {
  /** `:id` of the route. */
  readonly id = input.required<string>();
  /** `?tab=` of the route: `assignments`, or the capacity and calendar. */
  readonly tab = input<string | undefined>();

  private readonly api = inject(Api);
  private readonly auth = inject(AuthService);
  private readonly dialog = inject(MatDialog);

  protected readonly current = resource({
    params: () => this.id(),
    loader: ({ params }) => this.api.invoke(getResource, { id: params }),
  });
  /** Saved by the dialog since the page was loaded. */
  private readonly saved = signal<Resource | null>(null);
  protected readonly shown = computed<Resource | null>(() => {
    const saved = this.saved();
    if (saved?.id === this.id()) return saved;
    return this.current.hasValue() ? this.current.value() : null;
  });
  protected readonly canManage = computed(() => managesResources(this.auth.session()?.account.tenantRole));
  protected readonly holding = resourceHolding;
  protected readonly onAssignments = computed(() => this.tab() === 'assignments');
  /** The "Recurring tasks" tab (`?tab=recurring`, L11-US02). */
  protected readonly onRecurring = computed(() => this.tab() === 'recurring');
  /** The absences card, on the capacity tab: it tells who declares absences. */
  private readonly absences = viewChild(AbsencesCard);
  protected readonly canDeclare = computed(() => this.absences()?.canManage() ?? false);
  private readonly assignments = viewChild(ResourceAssignments);
  /** What the last replacement did, told above the tabs. */
  protected readonly notice = signal<{ key: string; params: Record<string, string> } | null>(null);

  protected declare(): void {
    this.absences()?.declare('#absence-declare');
  }

  protected replace(generic: Resource): void {
    this.notice.set(null);
    this.dialog
      .open<ReplaceDialog, ReplaceDialogData, ReplaceDialogResult>(ReplaceDialog, {
        data: { generic },
        width: 'min(600px, 100vw)',
        autoFocus: 'first-tabbable',
        restoreFocus: '#resource-replace',
      })
      .afterClosed()
      .subscribe((result) => {
        if (!result) return;
        const { replacement, person } = result;
        this.notice.set({
          key: replacement.deactivated ? 'resources.replace.doneDeactivated' : 'resources.replace.done',
          params: { generic: generic.displayName, person: person.displayName, count: String(replacement.moved.length) },
        });
        this.saved.set(null);
        this.current.reload();
        this.assignments()?.reload();
      });
  }

  protected edit(resource: Resource): void {
    this.dialog
      .open<ResourceDialog, ResourceDialogData, Resource>(ResourceDialog, {
        data: { resource },
        width: 'min(560px, 100vw)',
        autoFocus: 'first-tabbable',
        restoreFocus: '#resource-edit',
      })
      .afterClosed()
      .subscribe((saved) => {
        if (saved) this.saved.set(saved);
      });
  }
}
