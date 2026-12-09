import { Component, computed, inject, input, resource, signal } from '@angular/core';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, EmptyState, ErrorState, getPortalEntrance, isApiProblem, placeApiErrors, signUpOnPortal } from 'ui';

/**
 * Sign-up page of a portal that takes sign-ups (L13-US04): the email
 * first, which receives a link valid for 24 hours; the account is created
 * from that link (`verify-email`), once the address is proven.
 */
@Component({
  selector: 'portal-sign-up-page',
  imports: [EmptyState, ErrorState, MatButtonModule, MatFormFieldModule, MatInputModule, MatProgressBarModule, ReactiveFormsModule, RouterLink, TranslocoPipe],
  styleUrl: './account-page.scss',
  template: `
    @if (entrance.isLoading() && !entrance.hasValue()) {
      <mat-progress-bar mode="indeterminate" [attr.aria-label]="'state.loading' | transloco" />
    } @else if (notFound()) {
      <ui-empty-state icon="travel_explore" [headingLevel]="1" [title]="'portalSite.notFound' | transloco" [message]="'portalSite.notFoundHint' | transloco" />
    } @else if (entrance.error()) {
      <ui-error-state [error]="entrance.error()" [headingLevel]="1" (retry)="entrance.reload()" />
    } @else if (entrance.hasValue()) {
      <section class="card" aria-labelledby="sign-up-title">
        <h1 class="title" id="sign-up-title">{{ 'portalAccount.signUp.title' | transloco: { portal: entrance.value().name } }}</h1>
        @if (!entrance.value().selfSignupEnabled) {
          <p class="message error" role="alert">{{ 'errors.portal.sign_up_disabled' | transloco }}</p>
        } @else if (sentTo(); as email) {
          <p class="message info" role="status">{{ 'portalAccount.signUp.sent' | transloco: { email } }}</p>
        } @else {
          <p class="subtitle">{{ 'portalAccount.signUp.intro' | transloco }}</p>
          @if (errorKey(); as key) {
            <p class="message error" role="alert">{{ key | transloco }}</p>
          }
          <form class="form" [formGroup]="form" (ngSubmit)="submit()" novalidate>
            <mat-form-field class="field" appearance="outline">
              <mat-label>{{ 'portalAccount.email' | transloco }}</mat-label>
              <input matInput type="email" formControlName="email" autocomplete="email" required />
              @if (form.controls.email.getError('api'); as key) {
                <mat-error>{{ key | transloco }}</mat-error>
              } @else if (form.controls.email.hasError('required')) {
                <mat-error>{{ 'errors.field.required' | transloco }}</mat-error>
              } @else {
                <mat-error>{{ 'errors.field.email' | transloco }}</mat-error>
              }
            </mat-form-field>
            <button class="submit" matButton="filled" type="submit" [disabled]="busy()">
              {{ 'portalAccount.signUp.submit' | transloco }}
            </button>
          </form>
        }
        <div class="footer">
          <span>
            {{ 'portalAccount.signUp.haveAccount' | transloco }}
            <a class="link" [routerLink]="['/', slug(), 'sign-in']">{{ 'portalAccount.signUp.signIn' | transloco }}</a>
          </span>
        </div>
      </section>
    }
  `,
})
export class SignUpPage {
  /** Slug of the portal, from the route. */
  readonly slug = input.required<string>();

  private readonly api = inject(Api);
  protected readonly entrance = resource({
    params: () => this.slug(),
    loader: ({ params }) => this.api.invoke(getPortalEntrance, { slug: params }),
  });
  protected readonly notFound = computed(() => {
    const error = this.entrance.error();
    return isApiProblem(error) && error.status === 404;
  });

  protected readonly form = inject(FormBuilder).nonNullable.group({
    email: ['', [Validators.required, Validators.email]],
  });
  protected readonly busy = signal(false);
  protected readonly errorKey = signal<string | null>(null);
  /** The email the link went to. */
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
      await this.api.invoke(signUpOnPortal, { slug: this.slug(), body: { email } });
      this.sentTo.set(email);
    } catch (error) {
      this.errorKey.set(placeApiErrors(error, this.form.controls));
    } finally {
      this.busy.set(false);
    }
  }
}
