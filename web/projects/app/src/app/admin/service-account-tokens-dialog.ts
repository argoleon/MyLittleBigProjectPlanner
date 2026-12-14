import { Component, inject, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MAT_DIALOG_DATA, MatDialog, MatDialogModule } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatTableModule } from '@angular/material/table';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  ApiToken,
  ConfirmDialog,
  ConfirmDialogData,
  EmptyState,
  ErrorState,
  InstantPipe,
  LocalDatePipe,
  ServiceAccount,
  errorTranslationKey,
  isApiProblem,
  listServiceAccountTokens,
  revokeServiceAccountToken,
} from 'ui';

import { ApiTokenDialog, ApiTokenDialogData } from '../account/api-token-dialog';

/**
 * The API tokens of a service account (L15-US04): their scopes, expiry and
 * last use, each revoked after confirmation; a new one is created with the
 * dialog of personal tokens, its value shown once. A disabled service
 * account gets no new token.
 */
@Component({
  selector: 'app-service-account-tokens-dialog',
  imports: [
    EmptyState,
    ErrorState,
    InstantPipe,
    LocalDatePipe,
    MatButtonModule,
    MatDialogModule,
    MatIconModule,
    MatProgressBarModule,
    MatTableModule,
    TranslocoPipe,
  ],
  templateUrl: './service-account-tokens-dialog.html',
  styleUrl: './service-account-tokens-dialog.scss',
})
export class ServiceAccountTokensDialog {
  protected readonly principal = inject<ServiceAccount>(MAT_DIALOG_DATA);
  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);

  protected readonly columns = ['name', 'scopes', 'expiry', 'lastUse', 'actions'];
  protected readonly tokens = resource({
    loader: () => this.api.invoke(listServiceAccountTokens, { id: this.principal.id }),
  });
  protected readonly revoking = signal<string | null>(null);
  protected readonly notice = signal<{ ok: boolean; key: string } | null>(null);

  protected create(): void {
    this.notice.set(null);
    const data: ApiTokenDialogData = { serviceAccount: { id: this.principal.id, name: this.principal.name } };
    this.dialog
      .open<ApiTokenDialog, ApiTokenDialogData, ApiToken>(ApiTokenDialog, {
        data,
        width: 'min(560px, 100vw)',
        autoFocus: 'first-tabbable',
      })
      .afterClosed()
      .subscribe((created) => {
        if (created) this.tokens.reload();
      });
  }

  protected revoke(token: ApiToken): void {
    const data: ConfirmDialogData = {
      titleKey: 'admin.serviceAccounts.tokens.revokeTitle',
      messageKey: 'admin.serviceAccounts.tokens.revokeMessage',
      confirmKey: 'account.apiTokens.revoke',
      params: { name: token.name, account: this.principal.name },
    };
    this.dialog
      .open<ConfirmDialog, ConfirmDialogData, boolean>(ConfirmDialog, { data, width: 'min(480px, 100vw)' })
      .afterClosed()
      .subscribe((confirmed) => {
        if (confirmed) void this.confirmRevoke(token);
      });
  }

  private async confirmRevoke(token: ApiToken): Promise<void> {
    this.revoking.set(token.id);
    this.notice.set(null);
    try {
      await this.api.invoke(revokeServiceAccountToken, { id: this.principal.id, tokenId: token.id });
      this.notice.set({ ok: true, key: 'account.apiTokens.revoked' });
    } catch (error) {
      this.notice.set({ ok: false, key: isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown') });
    } finally {
      this.revoking.set(null);
      this.tokens.reload();
    }
  }
}
