import { Component, computed, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatAutocompleteModule, MatAutocompleteSelectedEvent } from '@angular/material/autocomplete';
import { MatButtonModule } from '@angular/material/button';
import { MatButtonToggleModule } from '@angular/material/button-toggle';
import { MAT_DIALOG_DATA, MatDialog, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  ConfirmDialog,
  ConfirmDialogData,
  createIssueLink,
  deleteIssueLink,
  errorTranslationKey,
  fieldErrorTranslationKey,
  isApiProblem,
} from 'ui';
import { firstValueFrom } from 'rxjs';

import { MAX_LAG_DAYS, lagText } from '../issues/dependency-lag-dialog';

/** A ticket of the Gantt, as the dialog names it. */
export interface GanttTicketRef {
  readonly id: string;
  readonly key: string;
  readonly title: string;
}

/** A dependency of the ticket: the link, the other ticket, its lag and whether it is met. */
export interface GanttDependencyEntry {
  readonly linkId: string;
  readonly ticket: GanttTicketRef;
  readonly lag: number;
  readonly violated: boolean;
}

export interface GanttDependenciesDialogData {
  readonly ticket: GanttTicketRef;
  readonly predecessors: readonly GanttDependencyEntry[];
  readonly successors: readonly GanttDependencyEntry[];
  /** The other tickets of the Gantt, those a dependency may be added with. */
  readonly candidates: readonly GanttTicketRef[];
}

/** The suggestions shown at most. */
const SUGGESTIONS = 20;

/**
 * The dependencies of a ticket of the Gantt, without the mouse (L12-US05):
 * those it waits for and those waiting for it, each removed after
 * confirming, and one added with another ticket of the Gantt, found by key
 * or title, and its lag; saved as "blocks" links. Closes with whether
 * anything changed, so that the chart is read again.
 */
@Component({
  selector: 'app-gantt-dependencies-dialog',
  imports: [
    FormsModule,
    MatAutocompleteModule,
    MatButtonModule,
    MatButtonToggleModule,
    MatDialogModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    TranslocoPipe,
  ],
  templateUrl: './dependencies-dialog.html',
  styleUrl: './dependencies-dialog.scss',
})
export class GanttDependenciesDialog {
  protected readonly data = inject<GanttDependenciesDialogData>(MAT_DIALOG_DATA);
  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);
  private readonly dialogRef = inject<MatDialogRef<GanttDependenciesDialog, boolean>>(MatDialogRef);

  protected readonly predecessors = signal<readonly GanttDependencyEntry[]>(this.data.predecessors);
  protected readonly successors = signal<readonly GanttDependencyEntry[]>(this.data.successors);
  private changed = false;

  /** What is added: a ticket this one waits for, or one waiting for it. */
  protected readonly role = signal<'predecessor' | 'successor'>('predecessor');
  protected readonly query = signal('');
  protected readonly other = signal<GanttTicketRef | null>(null);
  protected lag: number | null = 0;
  protected readonly maxLag = MAX_LAG_DAYS;
  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);
  protected readonly lagText = lagText;

  constructor() {
    // Closed by Escape or the backdrop too, it still says whether anything changed.
    this.dialogRef.disableClose = true;
    this.dialogRef.backdropClick().subscribe(() => this.close());
    this.dialogRef.keydownEvents().subscribe((event) => {
      if (event.key === 'Escape' && !event.defaultPrevented) this.close();
    });
  }

  /** The tickets matching what is typed, not already linked that way. */
  protected readonly suggestions = computed(() => {
    const taken = new Set((this.role() === 'predecessor' ? this.predecessors() : this.successors()).map((entry) => entry.ticket.id));
    const words = this.query().trim().toLowerCase();
    return this.data.candidates
      .filter((ticket) => !taken.has(ticket.id))
      .filter((ticket) => !words || `${ticket.key} ${ticket.title}`.toLowerCase().includes(words))
      .slice(0, SUGGESTIONS);
  });

  protected readonly display = (ticket: GanttTicketRef | null) => (ticket ? `${ticket.key} ${ticket.title}` : '');

  protected typed(value: string): void {
    this.query.set(value);
    this.other.set(null);
  }

  protected chosen(event: MatAutocompleteSelectedEvent): void {
    this.other.set(event.option.value as GanttTicketRef);
  }

  protected setRole(role: 'predecessor' | 'successor'): void {
    this.role.set(role);
    this.errorKey.set(null);
  }

  /** Adds the dependency chosen: saved at once. */
  protected async add(): Promise<void> {
    const other = this.other();
    const lag = this.lag ?? 0;
    if (!other) return;
    this.errorKey.set(null);
    if (!Number.isInteger(lag) || Math.abs(lag) > MAX_LAG_DAYS) {
      this.errorKey.set(fieldErrorTranslationKey('out_of_range'));
      return;
    }
    const predecessor = this.role() === 'predecessor' ? other : this.data.ticket;
    const successor = this.role() === 'predecessor' ? this.data.ticket : other;
    this.saving.set(true);
    try {
      const link = await this.api.invoke(createIssueLink, {
        idOrKey: predecessor.id,
        body: { relation: 'blocks', issue: successor.id, lagDays: lag },
      });
      const entry: GanttDependencyEntry = { linkId: link.id, ticket: other, lag, violated: false };
      (this.role() === 'predecessor' ? this.predecessors : this.successors).update((list) => [...list, entry]);
      this.changed = true;
      this.other.set(null);
      this.query.set('');
      this.lag = 0;
    } catch (error) {
      const lagError = isApiProblem(error) ? error.fieldErrors.find((e) => e.field === 'lagDays') : undefined;
      if (lagError) this.errorKey.set(fieldErrorTranslationKey(lagError.code));
      else this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
    } finally {
      this.saving.set(false);
    }
  }

  /** Removes `entry`, once confirmed. */
  protected async remove(entry: GanttDependencyEntry, role: 'predecessor' | 'successor'): Promise<void> {
    const data: ConfirmDialogData = {
      titleKey: 'gantt.dependencies.dialog.removeTitle',
      messageKey: 'gantt.dependencies.dialog.removeMessage',
      confirmKey: 'issue.links.remove',
      params: { key: entry.ticket.key },
    };
    const confirmed = await firstValueFrom(
      this.dialog.open<ConfirmDialog, ConfirmDialogData, boolean>(ConfirmDialog, { data, width: 'min(480px, 100vw)' }).afterClosed(),
    );
    if (!confirmed) return;
    this.errorKey.set(null);
    try {
      await this.api.invoke(deleteIssueLink, { idOrKey: this.data.ticket.id, linkId: entry.linkId });
      (role === 'predecessor' ? this.predecessors : this.successors).update((list) => list.filter((e) => e.linkId !== entry.linkId));
      this.changed = true;
    } catch (error) {
      this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
    }
  }

  protected close(): void {
    this.dialogRef.close(this.changed);
  }
}
