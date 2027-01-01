import { Component, effect, inject, input, resource, signal } from '@angular/core';
import { FormControl, FormGroup, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, ErrorState, InstantPipe, PlatformFirstAdmin, errorTranslationKey, getFirstAdmin, inviteFirstAdmin, isApiProblem } from 'ui';

/**
 * Invites the first admin of an organization (L18-US04), by email: they
 * choose their password themselves. Shown until the organization has an
 * active admin, who then manages its members.
 */
@Component({
  selector: 'app-first-admin-card',
  imports: [ErrorState, InstantPipe, MatButtonModule, MatFormFieldModule, MatIconModule, MatInputModule, ReactiveFormsModule, TranslocoPipe],
  templateUrl: './first-admin-card.html',
  styleUrl: './first-admin-card.scss',
})
export class FirstAdminCard {
  readonly organizationId = input.required<string>();

  private readonly api = inject(Api);

  protected readonly read = resource({
    params: () => this.organizationId(),
    loader: ({ params }) => this.api.invoke(getFirstAdmin, { id: params }),
  });
  protected readonly first = signal<PlatformFirstAdmin | null>(null);
  protected readonly email = new FormControl('', { nonNullable: true, validators: [Validators.required, Validators.email] });
  protected readonly form = new FormGroup({ email: this.email });
  protected readonly sending = signal(false);
  /** The address just invited. */
  protected readonly sentTo = signal<string | null>(null);
  protected readonly errorKey = signal<string | null>(null);

  constructor() {
    effect(() => {
      if (this.read.hasValue()) this.show(this.read.value());
    });
  }

  private show(first: PlatformFirstAdmin): void {
    this.first.set(first);
    // Ready to be sent again, or corrected.
    this.email.reset(first.invitation?.email ?? '');
  }

  protected async invite(): Promise<void> {
    this.email.setValue(this.email.value.trim());
    if (this.email.invalid) {
      this.email.markAsTouched();
      return;
    }
    if (this.sending()) return;
    this.sending.set(true);
    this.sentTo.set(null);
    this.errorKey.set(null);
    try {
      const first = await this.api.invoke(inviteFirstAdmin, { id: this.organizationId(), body: { email: this.email.value } });
      this.show(first);
      this.sentTo.set(first.invitation?.email ?? null);
    } catch (error) {
      this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
      // Someone became its admin meanwhile: nothing left to do here.
      if (isApiProblem(error) && error.code === 'tenant.has_admin') this.read.reload();
    } finally {
      this.sending.set(false);
    }
  }
}
