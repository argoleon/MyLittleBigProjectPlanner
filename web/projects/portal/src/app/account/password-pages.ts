import { Component, inject, input, signal } from '@angular/core';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, confirmPasswordReset, isApiProblem, placeApiErrors, requestPortalPasswordReset } from 'ui';

import { PASSWORD_MIN_LENGTH, sameAsPassword } from './account';

/**
 * "Forgot your password" of a portal (L13-US04): an external account
 * receives a link to choose a new one. The answer is the same whether the
 * email has an account or not.
 */
@Component({
  selector: 'portal-forgot-password-page',
  imports: [MatButtonModule, MatFormFieldModule, MatInputModule, ReactiveFormsModule, RouterLink, TranslocoPipe],
  styleUrl: './account-page.scss',
  template: `
    <section class="card" aria-labelledby="forgot-title">
      <h1 class="title" id="forgot-title">{{ 'portalAccount.forgotPassword.title' | transloco }}</h1>
      @if (sentTo(); as email) {
        <p class="message info" role="status">{{ 'portalAccount.forgotPassword.sent' | transloco: { email } }}</p>
      } @else {
        <p class="subtitle">{{ 'portalAccount.forgotPassword.intro' | transloco }}</p>
        @if (errorKey(); as key) {
          <p class="message error" role="alert">{{ key | transloco }}</p>
        }
        <form class="form" [formGroup]="form" (ngSubmit)="submit()" novalidate>
          <mat-form-field class="field" appearance="outline">
            <mat-label>{{ 'portalAccount.email' | transloco }}</mat-label>
            <input matInput type="email" formControlName="email" autocomplete="username" required />
            @if (form.controls.email.getError('api'); as key) {
              <mat-error>{{ key | transloco }}</mat-error>
            } @else if (form.controls.email.hasError('required')) {
              <mat-error>{{ 'errors.field.required' | transloco }}</mat-error>
            } @else {
              <mat-error>{{ 'errors.field.email' | transloco }}</mat-error>
            }
          </mat-form-field>
          <button class="submit" matButton="filled" type="submit" [disabled]="busy()">
            {{ 'portalAccount.forgotPassword.submit' | transloco }}
          </button>
        </form>
      }
      <a class="link back" [routerLink]="['/', slug(), 'sign-in']">{{ 'portalAccount.backToSignIn' | transloco }}</a>
    </section>
  `,
})
export class ForgotPasswordPage {
  /** Slug of the portal, from the route. */
  readonly slug = input.required<string>();

  private readonly api = inject(Api);
  protected readonly form = inject(FormBuilder).nonNullable.group({
    email: ['', [Validators.required, Validators.email]],
  });
  protected readonly busy = signal(false);
  protected readonly errorKey = signal<string | null>(null);
  protected readonly sentTo = signal<string | null>(null);

  protected async submit(): Promise<void> {
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    this.busy.set(true);
    this.errorKey.set(null);
    const email = this.form.controls.email.value.trim();
    try {
      await this.api.invoke(requestPortalPasswordReset, { slug: this.slug(), body: { email } });
      this.sentTo.set(email);
    } catch (error) {
      this.errorKey.set(placeApiErrors(error, this.form.controls));
    } finally {
      this.busy.set(false);
    }
  }
}

/** Chooses a new password with the token of an emailed link, then signs in again. */
@Component({
  selector: 'portal-reset-password-page',
  imports: [MatButtonModule, MatFormFieldModule, MatInputModule, ReactiveFormsModule, RouterLink, TranslocoPipe],
  styleUrl: './account-page.scss',
  template: `
    <section class="card" aria-labelledby="reset-title">
      <h1 class="title" id="reset-title">{{ 'portalAccount.resetPassword.title' | transloco }}</h1>
      @if (done()) {
        <p class="message info" role="status">{{ 'portalAccount.resetPassword.done' | transloco }}</p>
        <a class="secondary-action" matButton="filled" [routerLink]="['/', slug(), 'sign-in']">{{ 'portalAccount.backToSignIn' | transloco }}</a>
      } @else if (!token()) {
        <p class="message error" role="alert">{{ 'portalAccount.join.missingToken' | transloco }}</p>
        <a class="link" [routerLink]="['/', slug(), 'forgot-password']">{{ 'portalAccount.resetPassword.again' | transloco }}</a>
      } @else {
        <p class="subtitle">{{ 'portalAccount.resetPassword.intro' | transloco }}</p>
        @if (errorKey(); as key) {
          <p class="message error" role="alert">
            {{ key | transloco }}
            @if (refused()) {
              <a class="link" [routerLink]="['/', slug(), 'forgot-password']">{{ 'portalAccount.resetPassword.again' | transloco }}</a>
            }
          </p>
        }
        <form class="form" [formGroup]="form" (ngSubmit)="submit()" novalidate>
          <mat-form-field class="field" appearance="outline">
            <mat-label>{{ 'portalAccount.resetPassword.password' | transloco }}</mat-label>
            <input matInput type="password" formControlName="password" autocomplete="new-password" required />
            <mat-hint>{{ 'portalAccount.passwordHint' | transloco }}</mat-hint>
            @if (form.controls.password.hasError('required')) {
              <mat-error>{{ 'errors.field.required' | transloco }}</mat-error>
            } @else if (form.controls.password.hasError('minlength')) {
              <mat-error>{{ 'errors.field.too_short' | transloco }}</mat-error>
            } @else if (form.controls.password.getError('api'); as key) {
              <mat-error>{{ key | transloco }}</mat-error>
            }
          </mat-form-field>
          <mat-form-field class="field" appearance="outline">
            <mat-label>{{ 'portalAccount.confirmation' | transloco }}</mat-label>
            <input matInput type="password" formControlName="confirmation" autocomplete="new-password" required />
            <mat-error>{{ 'portalAccount.mismatch' | transloco }}</mat-error>
          </mat-form-field>
          <button class="submit" matButton="filled" type="submit" [disabled]="busy()">
            {{ 'portalAccount.resetPassword.submit' | transloco }}
          </button>
        </form>
      }
    </section>
  `,
})
export class ResetPasswordPage {
  /** Slug of the portal, from the route. */
  readonly slug = input.required<string>();
  /** Token of the emailed link (query parameter). */
  readonly token = input<string>();

  private readonly api = inject(Api);
  protected readonly form = inject(FormBuilder).nonNullable.group({
    password: ['', [Validators.required, Validators.minLength(PASSWORD_MIN_LENGTH)]],
    confirmation: ['', [Validators.required, sameAsPassword]],
  });
  protected readonly busy = signal(false);
  protected readonly errorKey = signal<string | null>(null);
  /** The link itself was refused: offer a new one. */
  protected readonly refused = signal(false);
  protected readonly done = signal(false);

  constructor() {
    this.form.controls.password.valueChanges.subscribe(() =>
      this.form.controls.confirmation.updateValueAndValidity({ emitEvent: false }),
    );
  }

  protected async submit(): Promise<void> {
    const token = this.token();
    if (!token) return;
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    this.busy.set(true);
    this.errorKey.set(null);
    this.refused.set(false);
    try {
      await this.api.invoke(confirmPasswordReset, { body: { token, password: this.form.controls.password.value } });
      this.done.set(true);
    } catch (error) {
      this.refused.set(isApiProblem(error) && error.translationKey === 'errors.auth.reset_token_invalid');
      this.errorKey.set(placeApiErrors(error, this.form.controls));
    } finally {
      this.busy.set(false);
    }
  }
}

