import { Component, inject, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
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
  errorTranslationKey,
  isApiProblem,
  listMyApiTokens,
  revokeMyApiToken,
} from 'ui';

import { ApiTokenDialog } from './api-token-dialog';

/**
 * Personal API tokens of the account (mockup 10, L15-US01): those of every
 * organization, with their scopes, expiry and last use; created in the
 * current organization, each revoked after confirmation. The value of a
 * token is shown once, by the creation dialog.
 */
@Component({
  selector: 'app-api-tokens-card',
  imports: [
    EmptyState,
    ErrorState,
    InstantPipe,
    LocalDatePipe,
    MatButtonModule,
    MatIconModule,
    MatProgressBarModule,
    MatTableModule,
    TranslocoPipe,
  ],
  templateUrl: './api-tokens-card.html',
  styleUrl: './api-tokens-card.scss',
})
export class ApiTokensCard {
  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);

  protected readonly columns = ['name', 'organization', 'scopes', 'expiry', 'lastUse', 'actions'];
  protected readonly tokens = resource({ loader: () => this.api.invoke(listMyApiTokens) });
  protected readonly revoking = signal<string | null>(null);
  protected readonly notice = signal<{ ok: boolean; key: string } | null>(null);

  protected create(): void {
    this.notice.set(null);
    this.dialog
      .open<ApiTokenDialog, void, ApiToken>(ApiTokenDialog, { width: 'min(560px, 100vw)', autoFocus: 'first-tabbable' })
      .afterClosed()
      .subscribe((created) => {
        if (created) this.tokens.reload();
      });
  }

  protected revoke(token: ApiToken): void {
    const data: ConfirmDialogData = {
      titleKey: 'account.apiTokens.revokeTitle',
      messageKey: 'account.apiTokens.revokeMessage',
      confirmKey: 'account.apiTokens.revoke',
      params: { name: token.name, organization: token.tenantName },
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
      await this.api.invoke(revokeMyApiToken, { id: token.id });
      this.notice.set({ ok: true, key: 'account.apiTokens.revoked' });
    } catch (error) {
      this.notice.set({ ok: false, key: isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown') });
    } finally {
      this.revoking.set(null);
      this.tokens.reload();
    }
  }
}
