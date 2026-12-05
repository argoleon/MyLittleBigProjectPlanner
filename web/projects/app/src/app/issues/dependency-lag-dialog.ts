import { Component, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MAT_DIALOG_DATA, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { TranslocoPipe } from '@jsverse/transloco';
import { IssueRelation, errorTranslationKey, fieldErrorTranslationKey, isApiProblem } from 'ui';

/** The largest lag, before or after, in working days (as the API bounds it). */
export const MAX_LAG_DAYS = 365;

/** The relations that are finish-to-start dependencies, which have a lag (L12-US04). */
export const DEPENDENCY_RELATIONS: readonly IssueRelation[] = ['blocks', 'blocked_by', 'depends_on', 'required_by'];

/** Whether `relation` is a dependency, which has a lag. */
export function isDependency(relation: IssueRelation | 'subtask'): boolean {
  return (DEPENDENCY_RELATIONS as readonly string[]).includes(relation);
}

/** The translation key of a lag of `lag` working days, and its signed number. */
export function lagText(lag: number): { key: string; params: { lag: string } } {
  const signed = lag > 0 ? `+${lag}` : lag < 0 ? `−${-lag}` : '0';
  return { key: Math.abs(lag) === 1 ? 'issue.links.lagOne' : 'issue.links.lagMany', params: { lag: signed } };
}

/** What the dialog asks about: a new dependency, or the lag of one. */
export interface DependencyLagDialogData {
  /** `new`: a dependency drawn on the Gantt; `change`: the lag of an existing one. */
  readonly mode: 'new' | 'change';
  /** The predecessor's and the successor's keys and summaries. */
  readonly predecessor: { readonly key: string; readonly summary: string };
  readonly successor: { readonly key: string; readonly summary: string };
  readonly lag: number;
  /** Saves the lag: the dialog closes once it is saved, and shows why not. */
  readonly save: (lag: number) => Promise<void>;
}

/**
 * The lag of a finish-to-start dependency (L12-US04), in working days of
 * the organization's calendar: asked when a dependency is drawn on the
 * Gantt, and to change it from a ticket's links. Saves through
 * `data.save`; closes with the lag saved.
 */
@Component({
  selector: 'app-dependency-lag-dialog',
  imports: [FormsModule, MatButtonModule, MatDialogModule, MatFormFieldModule, MatInputModule, TranslocoPipe],
  template: `
    <h2 mat-dialog-title>
      {{ (data.mode === 'new' ? 'issue.links.lagDialog.newTitle' : 'issue.links.lagDialog.changeTitle') | transloco }}
    </h2>
    <form (submit)="$event.preventDefault(); save()">
      <mat-dialog-content class="fields">
        @if (errorKey(); as key) {
          <p class="message error" role="alert">{{ key | transloco }}</p>
        }
        <p class="note">
          {{
            'issue.links.lagDialog.rule'
              | transloco
                : {
                    predecessor: data.predecessor.key + ' ' + data.predecessor.summary,
                    successor: data.successor.key + ' ' + data.successor.summary,
                  }
          }}
        </p>
        <mat-form-field appearance="outline">
          <mat-label>{{ 'issue.links.lagDialog.lag' | transloco }}</mat-label>
          <input
            matInput
            type="number"
            name="lag"
            class="lag"
            step="1"
            required
            [min]="-max"
            [max]="max"
            [(ngModel)]="lag"
            aria-describedby="lag-hint"
          />
          <mat-hint id="lag-hint">{{ 'issue.links.lagDialog.hint' | transloco }}</mat-hint>
        </mat-form-field>
        @if (lagErrorKey(); as key) {
          <p class="field-error" role="alert">{{ key | transloco }}</p>
        }
      </mat-dialog-content>
      <mat-dialog-actions align="end">
        <button matButton type="button" mat-dialog-close>{{ 'dialog.cancel' | transloco }}</button>
        <button matButton="filled" type="submit" class="confirm" [disabled]="saving()">
          {{ (data.mode === 'new' ? 'issue.links.lagDialog.add' : 'issue.links.lagDialog.save') | transloco }}
        </button>
      </mat-dialog-actions>
    </form>
  `,
  styleUrl: './issue-dialog.scss',
})
export class DependencyLagDialog {
  protected readonly data = inject<DependencyLagDialogData>(MAT_DIALOG_DATA);
  private readonly dialogRef = inject<MatDialogRef<DependencyLagDialog, number>>(MatDialogRef);

  protected readonly max = MAX_LAG_DAYS;
  protected lag: number | null = this.data.lag;
  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);
  protected readonly lagErrorKey = signal<string | null>(null);

  protected async save(): Promise<void> {
    const lag = this.lag;
    this.errorKey.set(null);
    this.lagErrorKey.set(null);
    if (lag === null || !Number.isInteger(lag) || Math.abs(lag) > MAX_LAG_DAYS) {
      this.lagErrorKey.set(fieldErrorTranslationKey('out_of_range'));
      return;
    }
    this.saving.set(true);
    try {
      await this.data.save(lag);
      this.dialogRef.close(lag);
    } catch (error) {
      const lagError = isApiProblem(error) ? error.fieldErrors.find((e) => e.field === 'lagDays') : undefined;
      if (lagError) this.lagErrorKey.set(fieldErrorTranslationKey(lagError.code));
      else this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
    } finally {
      this.saving.set(false);
    }
  }
}
