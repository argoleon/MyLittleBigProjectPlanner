import { Component, inject, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatTableModule } from '@angular/material/table';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  ConfirmDialog,
  ConfirmDialogData,
  EmptyState,
  ErrorState,
  InstantPipe,
  LocalNumberPipe,
  ServiceAccount,
  ServiceAccountStatusChip,
  errorTranslationKey,
  isApiProblem,
  listServiceAccounts,
  updateServiceAccount,
} from 'ui';

import { ServiceAccountDialog } from './service-account-dialog';
import { ServiceAccountTokensDialog } from './service-account-tokens-dialog';

/**
 * "Service accounts" tab of the administration (L15-US04): the principals
 * automations act as, with their tenant role, status, tokens and last use.
 * Tenant admins create, change, disable and enable them, and manage their
 * tokens; node roles are granted to them on each node, like a member's.
 */
@Component({
  selector: 'app-service-accounts-tab',
  imports: [
    EmptyState,
    ErrorState,
    InstantPipe,
    LocalNumberPipe,
    MatButtonModule,
    MatIconModule,
    MatProgressBarModule,
    MatTableModule,
    ServiceAccountStatusChip,
    TranslocoPipe,
  ],
  styleUrl: './members-tab.scss',
  templateUrl: './service-accounts-tab.html',
})
export class ServiceAccountsTab {
  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);

  protected readonly columns = ['name', 'role', 'status', 'tokens', 'lastUse', 'actions'];
  protected readonly accounts = resource({ loader: () => this.api.invoke(listServiceAccounts) });
  protected readonly notice = signal<{ ok: boolean; key: string; params?: Record<string, string> } | null>(null);
  /** The service account being disabled or enabled. */
  protected readonly toggling = signal<string | null>(null);

  protected edit(account?: ServiceAccount): void {
    this.notice.set(null);
    this.dialog
      .open<ServiceAccountDialog, ServiceAccount | undefined, ServiceAccount>(ServiceAccountDialog, {
        data: account,
        width: 'min(520px, 100vw)',
        autoFocus: 'first-tabbable',
      })
      .afterClosed()
      .subscribe((saved) => {
        if (!saved) return;
        this.notice.set({
          ok: true,
          key: account ? 'admin.serviceAccounts.saved' : 'admin.serviceAccounts.created',
          params: { name: saved.name },
        });
        this.accounts.reload();
        // A new service account gets its first token right away.
        if (!account) this.openTokens(saved);
      });
  }

  protected openTokens(account: ServiceAccount): void {
    this.dialog
      .open<ServiceAccountTokensDialog, ServiceAccount>(ServiceAccountTokensDialog, {
        data: account,
        width: 'min(760px, 100vw)',
        autoFocus: 'first-tabbable',
      })
      .afterClosed()
      .subscribe(() => this.accounts.reload());
  }

  /** Disables an enabled service account after confirmation; enables a disabled one. */
  protected toggle(account: ServiceAccount): void {
    if (account.disabled) {
      void this.setDisabled(account, false);
      return;
    }
    const data: ConfirmDialogData = {
      titleKey: 'admin.serviceAccounts.disableTitle',
      messageKey: 'admin.serviceAccounts.disableMessage',
      confirmKey: 'admin.serviceAccounts.disable',
      params: { name: account.name },
    };
    this.dialog
      .open<ConfirmDialog, ConfirmDialogData, boolean>(ConfirmDialog, { data, width: 'min(480px, 100vw)' })
      .afterClosed()
      .subscribe((confirmed) => {
        if (confirmed) void this.setDisabled(account, true);
      });
  }

  private async setDisabled(account: ServiceAccount, disabled: boolean): Promise<void> {
    this.toggling.set(account.id);
    this.notice.set(null);
    try {
      await this.api.invoke(updateServiceAccount, {
        id: account.id,
        'If-Match': `"${account.version}"`,
        body: {
          name: account.name,
          description: account.description ?? null,
          tenantRole: account.tenantRole,
          disabled,
        },
      });
      this.notice.set({
        ok: true,
        key: disabled ? 'admin.serviceAccounts.disabled' : 'admin.serviceAccounts.enabled',
        params: { name: account.name },
      });
    } catch (error) {
      this.notice.set({ ok: false, key: isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown') });
    } finally {
      this.toggling.set(null);
      this.accounts.reload();
    }
  }
}
