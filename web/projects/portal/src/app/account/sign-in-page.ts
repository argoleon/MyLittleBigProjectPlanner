import { Component, computed, inject, input, resource, signal } from '@angular/core';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  EmptyState,
  ErrorState,
  getPortalEntrance,
  isApiProblem,
  requestMagicLink,
  signInToPortal,
} from 'ui';

import { keyOf, portalExits, returnPath } from './account';

/** What the page says after an action. */
interface Notice {
  readonly ok: boolean;
  readonly key: string;
  readonly params?: Record<string, string>;
  /** The right password of an internal account: offer the organization's sign-in. */
  readonly organization?: boolean;
}

/**
 * Sign-in page of a portal (L13-US04), for external accounts: with a
 * password (and a verification code when the account has two-step
 * verification), or with a link emailed to them. Members of the organization
 * sign in through its own page (its SSO and two-step verification), which
 * comes back here. Links to sign up (when the portal takes sign-ups) and
 * to reset a forgotten password.
 */
@Component({
  selector: 'portal-sign-in-page',
  imports: [
    EmptyState,
    ErrorState,
    MatButtonModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatProgressBarModule,
    ReactiveFormsModule,
    RouterLink,
    TranslocoPipe,
  ],
  styleUrl: './account-page.scss',
  templateUrl: './sign-in-page.html',
})
export class SignInPage {
  /** Slug of the portal, from the route. */
  readonly slug = input.required<string>();
  /** Page of the portal to come back to (query parameter). */
  readonly returnUrl = input<string>();

  private readonly api = inject(Api);
  private readonly exits = portalExits();

  protected readonly entrance = resource({
    params: () => this.slug(),
    loader: ({ params }) => this.api.invoke(getPortalEntrance, { slug: params }),
  });
  protected readonly notFound = computed(() => {
    const error = this.entrance.error();
    return isApiProblem(error) && error.status === 404;
  });

  private readonly target = computed(() => returnPath(this.slug(), this.returnUrl()));
  protected readonly organizationHref = computed(() => this.exits.organizationSignInHref(this.target()));

  protected readonly form = inject(FormBuilder).nonNullable.group({
    email: ['', [Validators.required, Validators.email]],
    password: ['', Validators.required],
    code: '',
  });
  /** The password was right, the account asks for a verification code too. */
  protected readonly codeAsked = signal(false);
  protected readonly busy = signal(false);
  protected readonly notice = signal<Notice | null>(null);

  protected async signIn(): Promise<void> {
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    this.busy.set(true);
    this.notice.set(null);
    try {
      const { email, password, code } = this.form.getRawValue();
      const body = { email: email.trim(), password, ...(this.codeAsked() ? { code: code.trim() } : {}) };
      await this.api.invoke(signInToPortal, { slug: this.slug(), body });
      this.exits.open(this.target());
    } catch (error) {
      if (isApiProblem(error) && error.translationKey === 'errors.auth.code_required') this.codeAsked.set(true);
      const organization = isApiProblem(error) && error.code === 'portal.organization_sign_in';
      this.notice.set({ ok: false, key: keyOf(error), organization });
      this.busy.set(false);
    }
  }

  /** Emails a sign-in link to the email typed: the password is not needed. */
  protected async emailLink(): Promise<void> {
    const control = this.form.controls.email;
    if (control.invalid) {
      control.markAsTouched();
      return;
    }
    this.busy.set(true);
    this.notice.set(null);
    const email = control.value.trim();
    try {
      await this.api.invoke(requestMagicLink, { slug: this.slug(), body: { email } });
      this.notice.set({ ok: true, key: 'portalAccount.signIn.linkSent', params: { email } });
    } catch (error) {
      this.notice.set({ ok: false, key: keyOf(error) });
    } finally {
      this.busy.set(false);
    }
  }
}
