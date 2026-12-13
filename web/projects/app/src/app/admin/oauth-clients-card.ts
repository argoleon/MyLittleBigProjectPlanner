import { Component, inject, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  ConfirmDialog,
  ConfirmDialogData,
  ErrorState,
  InstantPipe,
  OAuthClient,
  deleteOAuthClient,
  errorTranslationKey,
  isApiProblem,
  listOAuthClients,
} from 'ui';

import { OAuthClientDialog } from './oauth-client-dialog';

/**
 * OAuth clients of the organization (L15-US03), in the "Authentication" tab:
 * those its admins registered and those that registered themselves (when
 * the policy lets them). Deleting one, after confirmation, stops every
 * authorization given to it at once.
 */
@Component({
  selector: 'app-oauth-clients-card',
  imports: [ErrorState, InstantPipe, MatButtonModule, MatIconModule, MatProgressBarModule, TranslocoPipe],
  styleUrl: './oauth-clients-card.scss',
  templateUrl: './oauth-clients-card.html',
})
export class OAuthClientsCard {
  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);

  protected readonly clients = resource({ loader: () => this.api.invoke(listOAuthClients) });
  protected readonly errorKey = signal<string | null>(null);

  protected register(): void {
    this.dialog
      .open<OAuthClientDialog, void, OAuthClient>(OAuthClientDialog, {
        width: 'min(560px, 100vw)',
        autoFocus: 'first-tabbable',
      })
      .afterClosed()
      .subscribe((created) => {
        if (created) this.clients.reload();
      });
  }

  protected remove(client: OAuthClient): void {
    const data: ConfirmDialogData = {
      titleKey: 'admin.oauthClients.deleteTitle',
      messageKey: 'admin.oauthClients.deleteMessage',
      confirmKey: 'admin.oauthClients.delete',
      params: { name: client.name },
    };
    this.dialog
      .open<ConfirmDialog, ConfirmDialogData, boolean>(ConfirmDialog, { data, width: 'min(480px, 100vw)' })
      .afterClosed()
      .subscribe((confirmed) => {
        if (confirmed) void this.confirmRemove(client);
      });
  }

  private async confirmRemove(client: OAuthClient): Promise<void> {
    this.errorKey.set(null);
    try {
      await this.api.invoke(deleteOAuthClient, { id: client.id });
    } catch (error) {
      this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
    } finally {
      this.clients.reload();
    }
  }
}
