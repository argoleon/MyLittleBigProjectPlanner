import { Component, inject, signal } from '@angular/core';
import { FormControl, FormGroup, ReactiveFormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MAT_DIALOG_DATA, MatDialogModule } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, Automation, AutomationTestResult, notBlank, testAutomation } from 'ui';

import { Words, doneWords, failureWords } from './automations';
import { placeApiErrors } from './form-errors';

/** A rule to try, and how to say what it would do. */
export interface AutomationTestData {
  readonly configId: string;
  readonly rule: Automation;
  readonly words: () => Words;
}

/** Says what a rule would do on a ticket (P02-US03); nothing is changed, nobody notified. */
@Component({
  selector: 'app-automation-test-dialog',
  imports: [MatButtonModule, MatDialogModule, MatFormFieldModule, MatInputModule, ReactiveFormsModule, TranslocoPipe],
  styleUrl: './automation-test-dialog.scss',
  template: `
    <h2 mat-dialog-title>{{ 'config.automations.test.title' | transloco: { name: data.rule.name } }}</h2>
    <form [formGroup]="form" (ngSubmit)="run()" novalidate>
      <mat-dialog-content class="fields">
        <p class="intro">{{ 'config.automations.test.intro' | transloco }}</p>
        @if (errorKey(); as key) {
          <p class="message error" role="alert">{{ key | transloco }}</p>
        }
        <mat-form-field appearance="outline">
          <mat-label>{{ 'config.automations.test.ticket' | transloco }}</mat-label>
          <input matInput class="ticket" formControlName="issue" autocomplete="off" required />
          @if (form.controls.issue.getError('api'); as key) {
            <mat-error>{{ key | transloco }}</mat-error>
          } @else if (form.controls.issue.hasError('required')) {
            <mat-error>{{ 'errors.field.required' | transloco }}</mat-error>
          } @else {
            <mat-hint>{{ 'config.automations.test.ticketHint' | transloco }}</mat-hint>
          }
        </mat-form-field>
        <div class="result" role="status">
          @if (result(); as result) {
            @if (result.failure; as failure) {
              @let why = failureOf(failure);
              <p class="outcome failed">{{ 'config.automations.test.fails' | transloco: { ticket: result.issueKey } }}</p>
              <p>{{ why.reason }}</p>
              @if (why.details.length > 0) {
                <ul>
                  @for (detail of why.details; track $index) {
                    <li>{{ detail }}</li>
                  }
                </ul>
              }
            } @else if (!result.conditionMet) {
              <p class="outcome">{{ 'config.automations.test.notMet' | transloco: { ticket: result.issueKey } }}</p>
            } @else {
              <p class="outcome">{{ 'config.automations.test.would' | transloco: { ticket: result.issueKey } }}</p>
              <ol>
                @for (done of result.actions; track $index) {
                  <li>{{ doneOf(done) }}</li>
                }
              </ol>
            }
          }
        </div>
      </mat-dialog-content>
      <mat-dialog-actions align="end">
        <button matButton type="button" mat-dialog-close>{{ 'dialog.close' | transloco }}</button>
        <button matButton="filled" type="submit" class="confirm" [disabled]="running()">
          {{ 'config.automations.test.run' | transloco }}
        </button>
      </mat-dialog-actions>
    </form>
  `,
})
export class AutomationTestDialog {
  protected readonly data = inject<AutomationTestData>(MAT_DIALOG_DATA);
  private readonly api = inject(Api);

  protected readonly form = new FormGroup({ issue: new FormControl('', { nonNullable: true, validators: notBlank }) });
  protected readonly running = signal(false);
  protected readonly errorKey = signal<string | null>(null);
  protected readonly result = signal<AutomationTestResult | null>(null);

  protected failureOf(failure: NonNullable<AutomationTestResult['failure']>) {
    return failureWords(failure, this.data.words());
  }

  protected doneOf(done: AutomationTestResult['actions'][number]): string {
    return doneWords(done, this.data.words());
  }

  protected async run(): Promise<void> {
    if (this.running()) return;
    const { issue } = this.form.controls;
    // An error of the API holds until the next try.
    issue.updateValueAndValidity();
    this.form.markAllAsTouched();
    this.errorKey.set(null);
    this.result.set(null);
    if (this.form.invalid) return;
    this.running.set(true);
    try {
      const { configId: id, rule } = this.data;
      this.result.set(await this.api.invoke(testAutomation, { id, automationId: rule.id, body: { issue: issue.value.trim().toUpperCase() } }));
    } catch (error) {
      this.errorKey.set(placeApiErrors(error, { issue }));
    } finally {
      this.running.set(false);
    }
  }
}
