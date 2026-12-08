import { Component, inject, input } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';
import { AuthLayout, AuthService } from 'ui';

import { MfaEnrollment } from './mfa-enrollment';

/**
 * Enrollment the tenant requires after the password: the member enables
 * two-step verification before reaching anything else.
 */
@Component({
  selector: 'app-enroll-page',
  imports: [AuthLayout, MfaEnrollment, TranslocoPipe],
  styleUrl: './auth-page.scss',
  template: `
    <ui-auth-layout>
      <h1 class="title">{{ 'auth.enroll.title' | transloco }}</h1>
      <p class="subtitle">{{ 'auth.enroll.intro' | transloco }}</p>
      <app-mfa-enrollment (finished)="continue()" />
    </ui-auth-layout>
  `,
})
export class EnrollPage {
  /** Page to show once signed in (query parameter). */
  readonly returnUrl = input<string>();

  private readonly auth = inject(AuthService);

  protected async continue(): Promise<void> {
    await this.auth.follow(this.returnUrl());
  }
}
