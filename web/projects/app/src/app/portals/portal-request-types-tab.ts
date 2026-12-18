import { CdkDrag, CdkDragDrop, CdkDragHandle, CdkDropList } from '@angular/cdk/drag-drop';
import { Component, computed, effect, inject, resource, signal, untracked } from '@angular/core';
import { FormGroup, ReactiveFormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatTableModule } from '@angular/material/table';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  EmptyState,
  ErrorState,
  PortalStatusLabel,
  RequestType,
  TranslatableInput,
  TranslationsForm,
  errorTranslationKey,
  getPortal,
  getRequestTypeOptions,
  isApiProblem,
  listPortalStatusLabels,
  listRequestTypes,
  reorderRequestTypes,
  setPortalStatusLabels,
  translationsForm,
  translationsValue,
  IconPipe,
} from 'ui';

import { placeApiErrors } from '../configuration/form-errors';
import { PortalContext } from './portal-settings-page';
import { RequestTypeDialog, RequestTypeDialogData, RequestTypeDialogResult } from './request-type-dialog';
import { STATUS_LABEL_MAX, reorderedIds, shownCount } from './request-types';

interface Notice {
  ok: boolean;
  key: string;
  params?: Record<string, string>;
}

/**
 * "Request types" tab of a portal's settings (mockup 23, L13-US02): the
 * request types requesters pick from, in their order (dragged, or moved
 * with the arrow buttons), each edited in a dialog; then the labels
 * requesters see for the statuses of their tickets.
 */
@Component({
  selector: 'app-portal-request-types-tab',
  imports: [
    IconPipe,
    CdkDrag,
    CdkDragHandle,
    CdkDropList,
    EmptyState,
    ErrorState,
    MatButtonModule,
    MatIconModule,
    MatProgressBarModule,
    MatTableModule,
    ReactiveFormsModule,
    TranslatableInput,
    TranslocoPipe,
  ],
  styleUrl: './portal-request-types-tab.scss',
  templateUrl: './portal-request-types-tab.html',
})
export class PortalRequestTypesTab {
  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);
  private readonly context = inject(PortalContext);

  protected readonly columns = ['handle', 'name', 'issueType', 'fields', 'actions'];
  protected readonly labelMax = STATUS_LABEL_MAX;
  private readonly portalId = computed(() => this.context.portal()?.id);
  protected readonly requestTypes = resource({
    params: () => this.portalId(),
    loader: ({ params }) => this.api.invoke(listRequestTypes, { id: params }),
  });
  protected readonly items = computed(() => (this.requestTypes.hasValue() ? this.requestTypes.value().items : []));
  private readonly options = resource({
    params: () => this.portalId(),
    loader: ({ params }) => this.api.invoke(getRequestTypeOptions, { id: params }),
  });
  protected readonly statuses = resource({
    params: () => this.portalId(),
    loader: ({ params }) => this.api.invoke(listPortalStatusLabels, { id: params }),
  });
  /** One translatable field per status, by status id. */
  protected readonly labelForms = signal<ReadonlyMap<string, TranslationsForm>>(new Map());
  protected readonly notice = signal<Notice | null>(null);
  protected readonly labelsNotice = signal<Notice | null>(null);
  protected readonly moving = signal(false);
  protected readonly savingLabels = signal(false);

  protected readonly shownCount = shownCount;

  constructor() {
    effect(() => {
      if (this.statuses.hasValue()) {
        const items = this.statuses.value().items;
        untracked(() => this.labelForms.set(new Map(items.map((s) => [s.statusId, translationsForm(s.labelTranslations, { maxLength: STATUS_LABEL_MAX, required: false })]))));
      }
    });
  }

  protected edit(requestType: RequestType | null): void {
    const portalId = this.portalId();
    if (!portalId || !this.options.hasValue()) return;
    this.notice.set(null);
    this.dialog
      .open<RequestTypeDialog, RequestTypeDialogData, RequestTypeDialogResult>(RequestTypeDialog, {
        data: { portalId, requestType, options: this.options.value() },
        width: 'min(760px, 100vw)',
        autoFocus: 'first-tabbable',
      })
      .afterClosed()
      .subscribe((result) => {
        if (!result) return;
        if ('saved' in result) {
          this.notice.set({ ok: true, key: 'portals.requestTypes.saved', params: { name: result.saved.name ?? '' } });
        } else {
          this.notice.set({ ok: true, key: 'portals.requestTypes.removed', params: { name: result.removed.name ?? '' } });
        }
        void this.refresh(portalId);
      });
  }

  protected drop(event: CdkDragDrop<RequestType[]>): void {
    if (event.previousIndex !== event.currentIndex) void this.move(event.previousIndex, event.currentIndex);
  }

  /** Moves `requestType` one place up (-1) or down (1): the keyboard alternative to dragging. */
  protected shift(requestType: RequestType, by: -1 | 1): void {
    const from = this.items().findIndex((r) => r.id === requestType.id);
    if (from >= 0) void this.move(from, from + by);
  }

  /** Moves the request type at `from` to `to`, one move at a time. */
  protected async move(from: number, to: number): Promise<void> {
    const id = this.portalId();
    if (!id || this.moving() || to < 0 || to >= this.items().length) return;
    const moved = this.items()[from];
    this.moving.set(true);
    try {
      const list = await this.api.invoke(reorderRequestTypes, { id, body: { ids: reorderedIds(this.items(), from, to) } });
      this.requestTypes.set(list);
      this.notice.set({ ok: true, key: 'portals.requestTypes.moved', params: { name: moved.name ?? '', position: String(to + 1) } });
    } catch (error) {
      this.notice.set({ ok: false, key: isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown') });
    } finally {
      this.moving.set(false);
    }
  }

  protected labelForm(status: PortalStatusLabel): TranslationsForm | undefined {
    return this.labelForms().get(status.statusId);
  }

  protected async saveLabels(): Promise<void> {
    const id = this.portalId();
    const forms = this.labelForms();
    if (!id) return;
    if ([...forms.values()].some((f) => f.invalid)) {
      for (const form of forms.values()) form.markAllAsTouched();
      return;
    }
    this.savingLabels.set(true);
    this.labelsNotice.set(null);
    const labels = [...forms.entries()].map(([statusId, form]) => ({ statusId, labelTranslations: translationsValue(form) }));
    try {
      this.statuses.set(await this.api.invoke(setPortalStatusLabels, { id, body: { labels } }));
      this.labelsNotice.set({ ok: true, key: 'portals.statusLabels.saved' });
    } catch (error) {
      // Field errors name `labels[i].labelTranslations.<language>`.
      const controls: Record<string, FormGroup> = {};
      [...forms.values()].forEach((form, i) => (controls[`labels[${i}].labelTranslations`] = form));
      const key = placeApiErrors(error, controls);
      if (key) this.labelsNotice.set({ ok: false, key });
    } finally {
      this.savingLabels.set(false);
    }
  }

  /** The request types and statuses again, and the portal (its count of request types). */
  private async refresh(portalId: string): Promise<void> {
    this.requestTypes.reload();
    this.statuses.reload();
    try {
      this.context.portal.set(await this.api.invoke(getPortal, { id: portalId }));
    } catch {
      // The settings page keeps the portal it has; the list is what matters here.
    }
  }
}
