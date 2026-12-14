import { Clipboard } from '@angular/cdk/clipboard';
import { Component, inject, signal } from '@angular/core';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatButtonToggleModule } from '@angular/material/button-toggle';
import { MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  CreatedOAuthClient,
  OAuthClient,
  OAuthClientKind,
  createOAuthClient,
  errorTranslationKey,
  fieldErrorTranslationKey,
  isApiProblem,
} from 'ui';

/** The most redirect URIs of a client (the API checks it too). */
export const MAX_REDIRECT_URIS = 10;

/** The redirect URIs typed in `text`, one per line, blank lines left out. */
export function redirectUrisOf(text: string): string[] {
  return text
    .split('\n')
    .map((line) => line.trim())
    .filter((line) => line.length > 0);
}

/**
 * Registers an OAuth client of the organization (L15-US03): its name, its
 * redirect URIs and whether it keeps a secret. The secret of a confidential
 * client is shown this once, with a button to copy it. Closes with the
 * client registered, or nothing.
 */
@Component({
  selector: 'app-oauth-client-dialog',
  imports: [
    MatButtonModule,
    MatButtonToggleModule,
    MatDialogModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    ReactiveFormsModule,
    TranslocoPipe,
  ],
  styleUrl: './oauth-client-dialog.scss',
  templateUrl: './oauth-client-dialog.html',
})
export class OAuthClientDialog {
  private readonly dialog = inject<MatDialogRef<OAuthClientDialog, OAuthClient>>(MatDialogRef);
  private readonly api = inject(Api);
  private readonly clipboard = inject(Clipboard);

  protected readonly form = inject(FormBuilder).nonNullable.group({
    name: ['', [Validators.required, Validators.maxLength(100)]],
    redirectUris: ['', Validators.required],
    kind: ['public' as OAuthClientKind],
  });
  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);
  /** Errors of the redirect URIs, by line, as the API found them. */
  protected readonly uriErrors = signal<readonly { uri: string; messageKey: string }[]>([]);
  protected readonly created = signal<CreatedOAuthClient | null>(null);
  protected readonly copied = signal(false);

  protected nameError(): string | null {
    const control = this.form.controls.name;
    if (control.hasError('required')) return 'errors.field.required';
    if (control.hasError('maxlength')) return 'errors.field.too_long';
    return (control.getError('api') as string | undefined) ?? null;
  }

  protected urisError(): string | null {
    const control = this.form.controls.redirectUris;
    if (control.hasError('required')) return 'errors.field.required';
    if (control.hasError('tooMany')) return 'admin.oauthClients.tooManyUris';
    return (control.getError('api') as string | undefined) ?? null;
  }

  protected async save(): Promise<void> {
    const uris = redirectUrisOf(this.form.controls.redirectUris.value);
    if (uris.length > MAX_REDIRECT_URIS) {
      this.form.controls.redirectUris.setErrors({ tooMany: true });
    }
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    this.saving.set(true);
    this.errorKey.set(null);
    this.uriErrors.set([]);
    const value = this.form.getRawValue();
    try {
      const created = await this.api.invoke(createOAuthClient, {
        body: { name: value.name.trim(), redirectUris: uris, kind: value.kind },
      });
      if (created.clientSecret) this.created.set(created);
      else this.dialog.close(created.client);
    } catch (error) {
      if (isApiProblem(error)) {
        const uriErrors = [];
        for (const fieldError of error.fieldErrors) {
          const messageKey = fieldErrorTranslationKey(fieldError.code);
          const line = /^redirectUris\[(\d+)\]$/.exec(fieldError.field);
          if (line) uriErrors.push({ uri: uris[Number(line[1])] ?? '', messageKey });
          const control = this.form.get(line ? 'redirectUris' : fieldError.field);
          control?.setErrors({ api: messageKey });
          control?.markAsTouched();
        }
        this.uriErrors.set(uriErrors);
      }
      this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
    } finally {
      this.saving.set(false);
    }
  }

  protected copy(): void {
    const secret = this.created()?.clientSecret;
    if (secret) this.copied.set(this.clipboard.copy(secret));
  }

  protected done(): void {
    this.dialog.close(this.created()?.client);
  }
}
