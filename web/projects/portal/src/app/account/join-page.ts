import { Component, effect, inject, input, signal } from '@angular/core';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  PortalEntry,
  PortalJoinBody,
  PortalLinkPreview,
  acceptPortalInvitation,
  completePortalSignUp,
  getPortalInvitation,
  getPortalSignUp,
  placeApiErrors,
} from 'ui';

import { PASSWORD_MIN_LENGTH, keyOf, linkRefused, portalExits, sameAsPassword } from './account';

/** Which emailed link the page uses (route data `kind`). */
export type JoinKind = 'invitation' | 'sign_up';

/**
 * Page of an emailed link that proves an address (L13-US04): an invitation
 * to the portal (`accept-invitation`) or a sign-up (`verify-email`). A new
 * account chooses its name and password here; an existing one joins as it
 * is. An external account is then signed in and lands on the portal; an
 * internal member is sent to the organization's sign-in.
 */
@Component({
  selector: 'portal-join-page',
  imports: [MatButtonModule, MatFormFieldModule, MatInputModule, MatProgressBarModule, ReactiveFormsModule, RouterLink, TranslocoPipe],
  styleUrl: './account-page.scss',
  templateUrl: './join-page.html',
})
export class JoinPage {
  /** Slug of the portal, from the route. */
  readonly slug = input.required<string>();
  /** Token of the emailed link (query parameter). */
  readonly token = input<string>();
  /** Which link this is (route data). */
  readonly kind = input<JoinKind>('invitation');

  private readonly api = inject(Api);
  private readonly exits = portalExits();

  protected readonly preview = signal<PortalLinkPreview | null>(null);
  protected readonly loading = signal(false);
  protected readonly submitting = signal(false);
  protected readonly errorKey = signal<string | null>(null);
  /** Joined with an internal account: it signs in through the organization. */
  protected readonly organization = signal(false);
  protected readonly organizationHref = () => this.exits.organizationSignInHref(`/${this.slug()}`);

  protected readonly form = inject(FormBuilder).nonNullable.group({
    displayName: ['', Validators.required],
    password: ['', [Validators.required, Validators.minLength(PASSWORD_MIN_LENGTH)]],
    confirmation: ['', [Validators.required, sameAsPassword]],
  });

  constructor() {
    this.form.controls.password.valueChanges.subscribe(() =>
      this.form.controls.confirmation.updateValueAndValidity({ emitEvent: false }),
    );
    effect(() => {
      const token = this.token();
      if (token) void this.show(this.slug(), token);
    });
  }

  private async show(slug: string, token: string): Promise<void> {
    this.loading.set(true);
    try {
      const fn = this.kind() === 'invitation' ? getPortalInvitation : getPortalSignUp;
      this.preview.set(await this.api.invoke(fn, { slug, body: { token } }));
    } catch (error) {
      this.errorKey.set(keyOf(error));
    } finally {
      this.loading.set(false);
    }
  }

  protected async submit(): Promise<void> {
    const token = this.token();
    const preview = this.preview();
    if (!token || !preview) return;
    if (preview.newAccount && this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    this.submitting.set(true);
    this.errorKey.set(null);
    const { displayName, password } = this.form.getRawValue();
    const body: PortalJoinBody = preview.newAccount ? { token, displayName: displayName.trim(), password } : { token };
    try {
      const fn = this.kind() === 'invitation' ? acceptPortalInvitation : completePortalSignUp;
      const entry: PortalEntry = await this.api.invoke(fn, { slug: this.slug(), body });
      if (entry.signedIn) {
        this.exits.open(`/${this.slug()}`);
        return;
      }
      this.organization.set(entry.organizationSignIn);
    } catch (error) {
      if (linkRefused(error)) this.preview.set(null);
      this.errorKey.set(placeApiErrors(error, this.form.controls));
    } finally {
      this.submitting.set(false);
    }
  }
}
