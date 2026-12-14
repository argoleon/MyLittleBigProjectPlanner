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
  OAuthGrant,
  errorTranslationKey,
  isApiProblem,
  listMyOAuthGrants,
  revokeMyOAuthGrant,
} from 'ui';

/**
 * Applications the account authorized through OAuth (mockup 10, L15-US03),
 * MCP clients among them: those of every organization, with their scopes and
 * last use; each revoked after confirmation, which stops its tokens at once.
 */
@Component({
  selector: 'app-oauth-grants-card',
  imports: [
    EmptyState,
    ErrorState,
    InstantPipe,
    MatButtonModule,
    MatIconModule,
    MatProgressBarModule,
    MatTableModule,
    TranslocoPipe,
  ],
  templateUrl: './oauth-grants-card.html',
  styleUrl: './api-tokens-card.scss',
})
export class OAuthGrantsCard {
  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);

  protected readonly columns = ['application', 'organization', 'scopes', 'granted', 'lastUse', 'actions'];
  protected readonly grants = resource({ loader: () => this.api.invoke(listMyOAuthGrants) });
  protected readonly revoking = signal<string | null>(null);
  protected readonly notice = signal<{ ok: boolean; messageKey: string } | null>(null);

  protected revoke(grant: OAuthGrant): void {
    const data: ConfirmDialogData = {
      titleKey: 'account.oauthGrants.revokeTitle',
      messageKey: 'account.oauthGrants.revokeMessage',
      confirmKey: 'account.oauthGrants.revoke',
      params: { name: grant.clientName, organization: grant.tenantName },
    };
    this.dialog
      .open<ConfirmDialog, ConfirmDialogData, boolean>(ConfirmDialog, { data, width: 'min(480px, 100vw)' })
      .afterClosed()
      .subscribe((confirmed) => {
        if (confirmed) void this.confirmRevoke(grant);
      });
  }

  private async confirmRevoke(grant: OAuthGrant): Promise<void> {
    this.revoking.set(grant.id);
    this.notice.set(null);
    try {
      await this.api.invoke(revokeMyOAuthGrant, { id: grant.id });
      this.notice.set({ ok: true, messageKey: 'account.oauthGrants.revoked' });
    } catch (error) {
      this.notice.set({
        ok: false,
        messageKey: isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'),
      });
    } finally {
      this.revoking.set(null);
      this.grants.reload();
    }
  }
}
