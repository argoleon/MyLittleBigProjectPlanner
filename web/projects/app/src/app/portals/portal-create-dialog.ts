import { Component, computed, inject, resource, signal } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatSelectModule } from '@angular/material/select';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, ErrorState, Portal, createPortal, listNodes } from 'ui';

import { placeApiErrors } from '../configuration/form-errors';
import { NAME_MAX, SLUG_MAX, SLUG_PATTERN, isLiveProject, slugFromName } from './portals';

/**
 * Creates a portal (L13-US01): its name, its address (suggested from the
 * name until edited) and its project. It starts as an internal draft; the
 * settings page does the rest. Closes with the portal created.
 */
@Component({
  selector: 'app-portal-create-dialog',
  imports: [ErrorState, MatButtonModule, MatDialogModule, MatFormFieldModule, MatInputModule, MatProgressBarModule, MatSelectModule, ReactiveFormsModule, TranslocoPipe],
  styleUrl: './portal-dialog.scss',
  template: `
    <h2 mat-dialog-title>{{ 'portals.create.title' | transloco }}</h2>
    <form [formGroup]="form" (ngSubmit)="save()" novalidate>
      <mat-dialog-content class="fields">
        @if (errorKey(); as errorKey) {
          <p class="message error" role="alert">{{ errorKey | transloco }}</p>
        }
        <mat-form-field appearance="outline">
          <mat-label>{{ 'portals.fields.name' | transloco }}</mat-label>
          <input matInput formControlName="name" [maxlength]="nameMax" required />
          @if (form.controls.name.hasError('required')) {
            <mat-error>{{ 'errors.field.required' | transloco }}</mat-error>
          } @else if (form.controls.name.getError('api'); as key) {
            <mat-error>{{ key | transloco }}</mat-error>
          }
        </mat-form-field>
        <mat-form-field appearance="outline">
          <mat-label>{{ 'portals.fields.slug' | transloco }}</mat-label>
          <span matTextPrefix>/portal/</span>
          <input matInput formControlName="slug" [maxlength]="slugMax" required (input)="slugEdited = true" />
          <mat-hint>{{ 'portals.fields.slugHint' | transloco }}</mat-hint>
          @if (form.controls.slug.hasError('required')) {
            <mat-error>{{ 'errors.field.required' | transloco }}</mat-error>
          } @else if (form.controls.slug.hasError('pattern')) {
            <mat-error>{{ 'portals.fields.slugFormat' | transloco }}</mat-error>
          } @else if (form.controls.slug.getError('api'); as key) {
            <mat-error>{{ key | transloco }}</mat-error>
          }
        </mat-form-field>
        @if (projects.error()) {
          <ui-error-state [error]="projects.error()" [headingLevel]="3" (retry)="projects.reload()" />
        } @else if (!projects.hasValue()) {
          <mat-progress-bar mode="indeterminate" [attr.aria-label]="'portals.fields.projectsLoading' | transloco" />
        } @else {
          <mat-form-field appearance="outline">
            <mat-label>{{ 'portals.fields.project' | transloco }}</mat-label>
            <mat-select formControlName="projectId" required>
              @for (project of choices(); track project.id) {
                <mat-option [value]="project.id">{{ project.name }} ({{ project.key }})</mat-option>
              }
            </mat-select>
            <mat-hint>{{ 'portals.fields.projectHint' | transloco }}</mat-hint>
            @if (form.controls.projectId.hasError('required')) {
              <mat-error>{{ 'errors.field.required' | transloco }}</mat-error>
            } @else if (form.controls.projectId.getError('api'); as key) {
              <mat-error>{{ key | transloco }}</mat-error>
            }
          </mat-form-field>
        }
      </mat-dialog-content>
      <mat-dialog-actions align="end">
        <button matButton type="button" mat-dialog-close>{{ 'dialog.cancel' | transloco }}</button>
        <button matButton="filled" type="submit" [disabled]="saving()">{{ 'portals.create.submit' | transloco }}</button>
      </mat-dialog-actions>
    </form>
  `,
})
export class PortalCreateDialog {
  private readonly api = inject(Api);
  private readonly dialogRef = inject<MatDialogRef<PortalCreateDialog, Portal>>(MatDialogRef);
  private readonly idempotencyKey = crypto.randomUUID();
  protected readonly nameMax = NAME_MAX;
  protected readonly slugMax = SLUG_MAX;

  protected readonly form = inject(FormBuilder).nonNullable.group({
    name: ['', [Validators.required, Validators.maxLength(NAME_MAX)]],
    slug: ['', [Validators.required, Validators.pattern(SLUG_PATTERN), Validators.minLength(2)]],
    projectId: ['', Validators.required],
  });
  /** Typed by hand: the name no longer suggests it. */
  protected slugEdited = false;
  protected readonly projects = resource({
    loader: () => this.api.invoke(listNodes, { type: 'project', limit: 200 }),
  });
  protected readonly choices = computed(() => (this.projects.hasValue() ? this.projects.value().items.filter(isLiveProject) : []));
  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  constructor() {
    this.form.controls.name.valueChanges.pipe(takeUntilDestroyed()).subscribe((name) => {
      if (!this.slugEdited) this.form.controls.slug.setValue(slugFromName(name));
    });
  }

  protected async save(): Promise<void> {
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    this.saving.set(true);
    this.errorKey.set(null);
    const value = this.form.getRawValue();
    try {
      const portal = await this.api.invoke(createPortal, {
        'Idempotency-Key': this.idempotencyKey,
        body: { name: value.name.trim(), slug: value.slug.trim(), projectId: value.projectId },
      });
      this.dialogRef.close(portal);
    } catch (error) {
      this.errorKey.set(placeApiErrors(error, this.form.controls));
    } finally {
      this.saving.set(false);
    }
  }
}
