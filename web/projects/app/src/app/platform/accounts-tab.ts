import { Component, computed, inject, signal } from '@angular/core';
import { FormControl, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { TranslocoPipe } from '@jsverse/transloco';
import { AccountTypeChip, Api, InstantPipe, PlatformAccount, errorTranslationKey, isApiProblem, lookUpAccount } from 'ui';

import { EraseAccountDialog } from './erase-account-dialog';

/**
 * "Accounts" tab of the platform administration (L18-US04): finds a global
 * account by its whole email, shows its organizations, and erases it (right
 * to erasure, §14). Accounts are not listed: the super admin knows who asked.
 */
@Component({
  selector: 'app-accounts-tab',
  imports: [AccountTypeChip, InstantPipe, MatButtonModule, MatFormFieldModule, MatIconModule, MatInputModule, ReactiveFormsModule, TranslocoPipe],
  templateUrl: './accounts-tab.html',
  styleUrl: './accounts-tab.scss',
})
export class AccountsTab {
  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);

  protected readonly email = new FormControl('', { nonNullable: true, validators: [Validators.required, Validators.email] });
  protected readonly searching = signal(false);
  protected readonly account = signal<PlatformAccount | null>(null);
  protected readonly notice = signal<{ ok: boolean; messageKey: string } | null>(null);
  /** Why the account cannot be erased, if it cannot; the API refuses it too. */
  protected readonly refusal = computed(() => {
    const account = this.account();
    if (account?.platformAdmin) return 'platform.accounts.isPlatformAdmin';
    return account?.tenants.some((tenant) => tenant.lastAdmin) ? 'platform.accounts.isLastAdmin' : null;
  });

  protected async find(): Promise<void> {
    if (this.email.invalid) {
      this.email.markAsTouched();
      return;
    }
    if (this.searching()) return;
    this.searching.set(true);
    this.notice.set(null);
    this.account.set(null);
    try {
      this.account.set(await this.api.invoke(lookUpAccount, { body: { email: this.email.value.trim() } }));
    } catch (error) {
      const messageKey = !isApiProblem(error)
        ? errorTranslationKey('unknown')
        : error.status === 404
          ? 'platform.accounts.notFound'
          : error.translationKey;
      this.notice.set({ ok: false, messageKey });
    } finally {
      this.searching.set(false);
    }
  }

  protected erase(account: PlatformAccount): void {
    this.dialog
      .open<EraseAccountDialog, PlatformAccount, boolean>(EraseAccountDialog, { data: account, width: 'min(560px, 100vw)' })
      .afterClosed()
      .subscribe((erased) => {
        if (!erased) return;
        this.account.set(null);
        this.email.reset();
        this.notice.set({ ok: true, messageKey: 'platform.accounts.erased' });
      });
  }
}
