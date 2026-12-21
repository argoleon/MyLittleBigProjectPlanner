import { Component, Signal, computed, inject, resource, signal } from '@angular/core';
import { toObservable, toSignal } from '@angular/core/rxjs-interop';
import { MatAutocompleteModule, MatAutocompleteSelectedEvent } from '@angular/material/autocomplete';
import { MatButtonModule } from '@angular/material/button';
import { MAT_DIALOG_DATA, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatSelectChange, MatSelectModule } from '@angular/material/select';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import {
  Api,
  Dashboard,
  DashboardShare,
  DashboardShareCandidate,
  DashboardShareRole,
  addDashboardShare,
  errorTranslationKey,
  fieldErrorTranslationKey,
  isApiProblem,
  listDashboardShareCandidates,
  pickedFromList,
  removeDashboardShare,
  updateDashboardShare,
} from 'ui';
import { debounceTime } from 'rxjs';

import { ifMatch } from './dashboard-layout';
import { alreadyShared, shareName, targetIcon } from './dashboard-sharing';

/** What the dialog works on: the dashboard as the page last saved it, and the page's queue of writes. */
export interface ShareDashboardDialogData {
  readonly dashboard: Signal<Dashboard | null>;
  /**
   * Runs `op` after the page's writes in progress, on the dashboard they
   * left: resolves with the dashboard it leaves (`null`: the member no
   * longer sees it), rejects with the API's problem.
   */
  readonly write: (op: (saved: Dashboard) => Promise<Dashboard | null>) => Promise<Dashboard | null>;
}

/** The choice "everyone in the organization", beside the members, groups and teams found. */
const ORGANIZATION = { target: 'organization', id: '', name: '' } as const satisfies DashboardShareCandidate;

/**
 * Shares a dashboard (L14-US04): with a member, a group, a team or the
 * whole organization, as viewer or editor; lists its shares, each with its
 * role to change and a button to revoke it. Every change is saved at once
 * through the page, which shows the dashboard it leaves.
 */
@Component({
  selector: 'app-share-dashboard-dialog',
  imports: [
    MatAutocompleteModule,
    MatButtonModule,
    MatDialogModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatSelectModule,
    TranslocoPipe,
  ],
  templateUrl: './share-dashboard-dialog.html',
  styleUrl: './share-dashboard-dialog.scss',
})
export class ShareDashboardDialog {
  protected readonly data = inject<ShareDashboardDialogData>(MAT_DIALOG_DATA);
  private readonly dialogRef = inject<MatDialogRef<ShareDashboardDialog>>(MatDialogRef);
  private readonly api = inject(Api);
  private readonly transloco = inject(TranslocoService);
  protected readonly organization = ORGANIZATION;
  protected readonly roles: readonly DashboardShareRole[] = ['viewer', 'editor'];

  protected readonly dashboard = this.data.dashboard;
  protected readonly shares = computed(() => this.dashboard()?.shares ?? []);
  protected readonly query = signal('');
  /** The search is used: candidates load from then on. */
  protected readonly active = signal(false);
  protected readonly chosen = signal<DashboardShareCandidate | null>(null);
  protected readonly role = signal<DashboardShareRole>('viewer');
  protected readonly busy = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  private readonly debounced = toSignal(toObservable(this.query).pipe(debounceTime(250)), { initialValue: '' });
  private readonly candidates = resource({
    params: () => (this.active() ? { search: this.debounced().trim() } : undefined),
    loader: ({ params }) => this.api.invoke(listDashboardShareCandidates, { search: params.search || undefined }),
  });

  protected readonly offerOrganization = computed(
    () => !this.shares().some((s) => s.target === 'organization') && this.query().trim() === '',
  );
  /** The candidates found and not shared with yet, by kind. */
  protected readonly found = computed(() => {
    const items = this.candidates.hasValue() ? this.candidates.value() : [];
    const left = items.filter((c) => !alreadyShared(this.shares(), c));
    return (['member', 'group', 'team'] as const)
      .map((target) => ({ target, labelKey: `dashboards.share.kinds.${target}`, items: left.filter((c) => c.target === target) }))
      .filter((group) => group.items.length > 0);
  });
  protected readonly chosenLabel = computed(() => {
    const chosen = this.chosen();
    if (!chosen) return this.query();
    return chosen.target === 'organization' ? this.transloco.translate<string>('dashboards.sharing.organization') : chosen.name;
  });

  protected icon = targetIcon;

  protected label(share: DashboardShare): string {
    return shareName(share, (key, params) => this.transloco.translate<string>(key, params));
  }

  protected typed(value: string): void {
    this.chosen.set(null);
    this.query.set(value);
  }

  protected choose(event: MatAutocompleteSelectedEvent): void {
    this.chosen.set(event.option.value as DashboardShareCandidate);
  }

  protected async add(): Promise<void> {
    const chosen = this.chosen();
    if (!chosen) return;
    const role = this.role();
    const done = await this.run((saved) =>
      this.api.invoke(addDashboardShare, {
        id: saved.id,
        'If-Match': ifMatch(saved.version),
        body: chosen.target === 'organization' ? { target: 'organization', role } : { target: chosen.target, targetId: chosen.id, role },
      }),
    );
    if (done) {
      this.chosen.set(null);
      this.query.set('');
    }
  }

  /** Saved only from its open list, not at each arrow key (RGAA 7.4). */
  protected async changeRole(share: DashboardShare, change: MatSelectChange<DashboardShareRole>): Promise<void> {
    const role = change.value;
    if (!pickedFromList(change, share.role) || role === share.role) return;
    await this.run((saved) =>
      this.api.invoke(updateDashboardShare, { id: saved.id, shareId: share.id, 'If-Match': ifMatch(saved.version), body: { role } }),
    );
  }

  protected async revoke(share: DashboardShare): Promise<void> {
    await this.run(async (saved) => {
      const left = await this.api.invoke(removeDashboardShare, { id: saved.id, shareId: share.id, 'If-Match': ifMatch(saved.version) });
      return left ?? null;
    });
  }

  /** Runs a write through the page; shows its refusal; closes once the member no longer sees the dashboard. */
  private async run(op: (saved: Dashboard) => Promise<Dashboard | null>): Promise<boolean> {
    this.busy.set(true);
    this.errorKey.set(null);
    try {
      const left = await this.data.write(op);
      if (!left) this.dialogRef.close();
      return true;
    } catch (error) {
      const field = isApiProblem(error) ? error.fieldErrors[0] : undefined;
      if (field) this.errorKey.set(fieldErrorTranslationKey(field.code));
      else this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
      return false;
    } finally {
      this.busy.set(false);
    }
  }
}
