import { Component, computed, inject, resource, signal } from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { FormControl, ReactiveFormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatMenuModule } from '@angular/material/menu';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatTableModule } from '@angular/material/table';
import { TranslocoPipe } from '@jsverse/transloco';
import { debounceTime } from 'rxjs';
import {
  Api,
  ConfirmDialog,
  ConfirmDialogData,
  EmptyState,
  ErrorState,
  InstantPipe,
  PortalInvitation,
  PortalInvitationStatusChip,
  errorTranslationKey,
  isApiProblem,
  listPortalInvitations,
  resendPortalInvitation,
  revokePortalInvitation,
} from 'ui';

import { PortalInviteDialog, PortalInviteDialogData } from './portal-invite-dialog';
import { PortalContext } from './portal-settings-page';

/** Invitations are listed by pages of this size. */
const PAGE_SIZE = 50;

/** What an invitation's actions menu offers. */
export function invitationActions(invitation: PortalInvitation): { resend: boolean; revoke: boolean } {
  return {
    // A revoked invitation is sent again by inviting the email again.
    resend: invitation.status === 'pending' || invitation.status === 'expired',
    revoke: invitation.status !== 'revoked',
  };
}

interface Notice {
  ok: boolean;
  key: string;
  params?: Record<string, string>;
}

const keyOf = (error: unknown): string => (isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));

/**
 * "Invitations" tab of a portal's settings (L13-US04): invite an email,
 * send an invitation again, revoke it. Accepting one gives an account for
 * the portal; on an invitation-only portal, only invited accounts get in.
 * An internal portal takes no invitations.
 */
@Component({
  selector: 'app-portal-invitations-tab',
  imports: [
    EmptyState,
    ErrorState,
    InstantPipe,
    MatButtonModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatMenuModule,
    MatProgressBarModule,
    MatTableModule,
    PortalInvitationStatusChip,
    ReactiveFormsModule,
    TranslocoPipe,
  ],
  styleUrl: './portal-invitations-tab.scss',
  templateUrl: './portal-invitations-tab.html',
})
export class PortalInvitationsTab {
  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);
  private readonly context = inject(PortalContext);

  protected readonly columns = ['email', 'status', 'invitedBy', 'actions'];
  protected readonly searchControl = new FormControl('', { nonNullable: true });
  private readonly search = toSignal(this.searchControl.valueChanges.pipe(debounceTime(300)), { initialValue: '' });
  private readonly portalId = computed(() => this.context.portal()?.id);
  protected readonly internal = computed(() => this.context.portal()?.visibility === 'internal');
  protected readonly notice = signal<Notice | null>(null);
  private readonly more = signal<readonly PortalInvitation[]>([]);
  private readonly moreCursor = signal<string | null | undefined>(undefined);
  protected readonly loadingMore = signal(false);

  protected readonly invitations = resource({
    params: () => {
      const id = this.portalId();
      return id ? { id, search: this.search().trim() || undefined } : undefined;
    },
    loader: ({ params }) => {
      // A new search starts from its first page.
      this.more.set([]);
      this.moreCursor.set(undefined);
      return this.api.invoke(listPortalInvitations, { ...params, limit: PAGE_SIZE });
    },
  });
  protected readonly rows = computed(() => [...(this.invitations.hasValue() ? this.invitations.value().items : []), ...this.more()]);
  protected readonly nextCursor = computed(() => {
    const more = this.moreCursor();
    if (more !== undefined) return more;
    return this.invitations.hasValue() ? this.invitations.value().nextCursor : null;
  });

  protected readonly actionsOf = invitationActions;
  protected readonly trackRow = (_: number, row: PortalInvitation): string => row.id;

  /** `id` of a row's actions button: its dialogs give the focus back to it. */
  protected actionsId(invitation: PortalInvitation): string {
    return `invitation-actions-${invitation.id}`;
  }

  protected invite(): void {
    const portalId = this.portalId();
    if (!portalId) return;
    this.dialog
      .open<PortalInviteDialog, PortalInviteDialogData, PortalInvitation>(PortalInviteDialog, {
        data: { portalId },
        width: 'min(520px, 100vw)',
        autoFocus: 'first-tabbable',
      })
      .afterClosed()
      .subscribe((invitation) => {
        if (!invitation) return;
        this.notice.set({ ok: true, key: 'portalInvitations.invited', params: { email: invitation.email } });
        this.invitations.reload();
      });
  }

  protected async loadMore(): Promise<void> {
    const id = this.portalId();
    const cursor = this.nextCursor();
    if (!id || !cursor) return;
    this.loadingMore.set(true);
    try {
      const page = await this.api.invoke(listPortalInvitations, {
        id,
        search: this.search().trim() || undefined,
        limit: PAGE_SIZE,
        cursor,
      });
      this.more.update((more) => [...more, ...page.items]);
      this.moreCursor.set(page.nextCursor);
    } catch (error) {
      this.notice.set({ ok: false, key: keyOf(error) });
    } finally {
      this.loadingMore.set(false);
    }
  }

  protected async resend(invitation: PortalInvitation): Promise<void> {
    const id = this.portalId();
    if (!id) return;
    try {
      await this.api.invoke(resendPortalInvitation, { id, invitationId: invitation.id });
      this.notice.set({ ok: true, key: 'portalInvitations.resent', params: { email: invitation.email } });
      this.invitations.reload();
    } catch (error) {
      this.notice.set({ ok: false, key: keyOf(error) });
    }
  }

  protected revoke(invitation: PortalInvitation): void {
    const id = this.portalId();
    if (!id) return;
    this.dialog
      .open<ConfirmDialog, ConfirmDialogData, boolean>(ConfirmDialog, {
        data: {
          titleKey: 'portalInvitations.revokeTitle',
          messageKey: 'portalInvitations.revokeMessage',
          confirmKey: 'portalInvitations.revoke',
          params: { email: invitation.email },
        },
        width: 'min(480px, 100vw)',
        restoreFocus: `#${this.actionsId(invitation)}`,
      })
      .afterClosed()
      .subscribe(async (confirmed) => {
        if (!confirmed) return;
        try {
          await this.api.invoke(revokePortalInvitation, { id, invitationId: invitation.id, 'If-Match': `"${invitation.version}"` });
          this.notice.set({ ok: true, key: 'portalInvitations.revoked', params: { email: invitation.email } });
          this.invitations.reload();
        } catch (error) {
          this.notice.set({ ok: false, key: keyOf(error) });
        }
      });
  }
}
