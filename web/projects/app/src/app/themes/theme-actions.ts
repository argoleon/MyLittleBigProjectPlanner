import { Injectable, inject, signal } from '@angular/core';
import { MatDialog } from '@angular/material/dialog';
import { firstValueFrom } from 'rxjs';
import { Api, ConfirmDialog, ConfirmDialogData, Theme, deleteMyTheme, deleteTheme, errorTranslationKey, isApiProblem } from 'ui';

import { AppThemes } from './app-themes';
import type { ThemeDialog, ThemeDialogData } from './theme-dialog';

/** What a screen says after an action. */
export interface ThemeNotice {
  readonly ok: boolean;
  readonly messageKey: string;
  readonly params?: Record<string, string>;
}

/** Creating, changing and deleting themes, for the screens that list them. Provided by each. */
@Injectable()
export class ThemeActions {
  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);
  private readonly themes = inject(AppThemes);

  readonly notice = signal<ThemeNotice | null>(null);

  /** Opens the editor (with the color library, loaded then); the theme saved, or none. */
  async edit(data: ThemeDialogData): Promise<Theme | undefined> {
    const dialog = await import('./theme-dialog');
    const saved = await firstValueFrom(
      this.dialog
        .open<ThemeDialog, ThemeDialogData, Theme>(dialog.ThemeDialog, {
          data,
          width: 'min(1080px, 100vw)',
          maxWidth: '100vw',
          autoFocus: 'first-tabbable',
        })
        .afterClosed(),
    );
    if (!saved) return undefined;
    await this.run(() => this.themes.reload(), { ok: true, messageKey: 'themes.saved', params: { name: saved.name } });
    return saved;
  }

  async remove(owner: ThemeDialogData['owner'], theme: Theme): Promise<void> {
    const data: ConfirmDialogData = {
      titleKey: 'themes.deleteTitle',
      messageKey: owner === 'organization' ? 'themes.deleteOrganizationMessage' : 'themes.deletePersonalMessage',
      confirmKey: 'themes.deleteConfirm',
      params: { name: theme.name },
    };
    const confirmed = await firstValueFrom(
      this.dialog.open<ConfirmDialog, ConfirmDialogData, boolean>(ConfirmDialog, { data, width: 'min(480px, 100vw)' }).afterClosed(),
    );
    if (!confirmed) return;
    const params = { id: theme.id, 'If-Match': `"${theme.version}"` };
    await this.run(
      async () => {
        await (owner === 'organization' ? this.api.invoke(deleteTheme, params) : this.api.invoke(deleteMyTheme, params));
        await this.themes.reload();
      },
      { ok: true, messageKey: 'themes.deleted', params: { name: theme.name } },
    );
  }

  /** Does `action`, then says `done`, or what went wrong. */
  async run(action: () => Promise<void>, done: ThemeNotice): Promise<void> {
    try {
      await action();
      this.notice.set(done);
    } catch (error) {
      this.notice.set({ ok: false, messageKey: isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown') });
    }
  }
}
