import { Component, computed, effect, inject, input, resource, signal } from '@angular/core';
import { AbstractControl, FormControl, FormGroup, ReactiveFormsModule, ValidatorFn, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatDatepickerModule } from '@angular/material/datepicker';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatSelectModule } from '@angular/material/select';
import { Router, RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  AttachmentUploader,
  EmptyState,
  ErrorState,
  FieldRaw,
  ISSUE_PRIORITY,
  IssueFormField,
  IssuePriority,
  LocaleService,
  PortalRequestField,
  PortalRequestType,
  apiValue,
  controlOf,
  errorKeyOf,
  formatFileSize,
  listPortalRequestTypes,
  placeApiErrors,
  submitPortalRequest,
  toLocalDate,
} from 'ui';
import { FieldInput } from 'ui/field-input';
import { RichTextDoc, RichTextEditor } from 'ui/rich-text';

import { CurrentPortal } from '../current-portal';

/** What a request page is told by the form that created the request. */
export interface CreatedState {
  /** Files that could not be attached. */
  readonly failedUploads?: readonly string[];
}

/** Summary length the server accepts (`domain::issues::SUMMARY_MAX_CHARS`). */
const SUMMARY_MAX_CHARS = 255;

/** A rich text document is required: anything but nothing. */
const requiredDoc: ValidatorFn = (control) => (control.value ? null : { required: true });

/**
 * A custom field of the form, as the shared field input takes it: the
 * request type's label and its `required` flag win over the configuration's.
 */
export function formFieldOf(entry: PortalRequestField): IssueFormField | null {
  if (!entry.field) return null;
  return { ...entry.field, label: entry.label ?? entry.field.label, mode: entry.required ? 'required' : 'visible' };
}

/**
 * The form of a request type (L13-US03, mockup 06), built from its fields
 * in order: the built-in ones (summary, description, priority, due date)
 * and the custom ones the configuration offers, each with its label, help
 * and required flag; then files to attach. The request is created first,
 * then each file is uploaded to it; the requester lands on the request.
 * A visitor without an account is asked to sign in (requests without an
 * account come with L13-US05).
 */
@Component({
  selector: 'portal-request-form-page',
  imports: [
    EmptyState,
    ErrorState,
    FieldInput,
    MatButtonModule,
    MatDatepickerModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatProgressBarModule,
    MatSelectModule,
    ReactiveFormsModule,
    RichTextEditor,
    RouterLink,
    TranslocoPipe,
  ],
  styleUrl: './request-form-page.scss',
  templateUrl: './request-form-page.html',
})
export class RequestFormPage {
  /** Slug of the portal, from the parent route. */
  readonly slug = input.required<string>();
  /** The request type, from the route. */
  readonly requestTypeId = input.required<string>();

  private readonly api = inject(Api);
  private readonly router = inject(Router);
  private readonly uploader = inject(AttachmentUploader);
  private readonly locale = inject(LocaleService);
  protected readonly portal = inject(CurrentPortal);
  protected readonly priorities = ISSUE_PRIORITY;
  protected readonly summaryMax = SUMMARY_MAX_CHARS;

  protected readonly requestTypes = resource({
    params: () => ({ slug: this.slug(), language: this.locale.language() }),
    loader: ({ params }) => this.api.invoke(listPortalRequestTypes, { slug: params.slug, 'Accept-Language': params.language }),
  });
  /** The request type of the route; null once known to be gone (or never offered). */
  protected readonly requestType = computed<PortalRequestType | null | undefined>(() => {
    if (!this.requestTypes.hasValue()) return undefined;
    return this.requestTypes.value().items.find((t) => t.id === this.requestTypeId()) ?? null;
  });

  protected readonly form = new FormGroup({
    summary: new FormControl('', { nonNullable: true }),
    description: new FormControl<RichTextDoc | null>(null),
    priority: new FormControl<IssuePriority | null>(null),
    dueDate: new FormControl<Date | null>(null),
  });
  /** The custom fields, by field id. */
  protected readonly fieldControls = new FormGroup<Record<string, FormControl<FieldRaw>>>({});
  /** Files to attach once the request exists. */
  protected readonly files = signal<readonly File[]>([]);
  protected readonly submitting = signal(false);
  /** Translation key of a failure no field holds. */
  protected readonly errorKey = signal<string | null>(null);
  /** Sending the form again after a lost answer creates nothing twice. */
  private readonly idempotencyKey = crypto.randomUUID();

  constructor() {
    // The checks follow the form of the request type: what it requires.
    effect(() => {
      const type = this.requestType();
      if (!type) return;
      const { summary, description, priority, dueDate } = this.form.controls;
      summary.setValidators([Validators.required, Validators.maxLength(SUMMARY_MAX_CHARS)]);
      const builtins = new Map(type.fields.filter((f) => f.builtin).map((f) => [f.builtin, f.required]));
      description.setValidators(builtins.get('description') ? requiredDoc : null);
      priority.setValidators(builtins.get('priority') ? Validators.required : null);
      dueDate.setValidators(builtins.get('due_date') ? Validators.required : null);
      for (const control of Object.values(this.form.controls)) control.updateValueAndValidity({ emitEvent: false });
      for (const entry of type.fields) {
        const field = formFieldOf(entry);
        if (field && !this.fieldControls.contains(field.fieldId)) this.fieldControls.addControl(field.fieldId, controlOf(field));
      }
    });
  }

  protected formFieldOf(entry: PortalRequestField): IssueFormField | null {
    return formFieldOf(entry);
  }

  protected fieldControl(field: IssueFormField): FormControl<FieldRaw> {
    return this.fieldControls.controls[field.fieldId];
  }

  protected error(control: AbstractControl): string | null {
    return errorKeyOf(control as FormControl<unknown>);
  }

  protected size(bytes: number): string {
    return formatFileSize(bytes, this.locale.formattingLocale());
  }

  protected pick(input: HTMLInputElement): void {
    const picked = Array.from(input.files ?? []);
    this.files.update((files) => [...files, ...picked]);
    input.value = '';
  }

  protected unpick(index: number): void {
    this.files.update((files) => files.filter((_, i) => i !== index));
  }

  protected async submit(type: PortalRequestType): Promise<void> {
    if (this.form.invalid || this.fieldControls.invalid) {
      this.form.markAllAsTouched();
      this.fieldControls.markAllAsTouched();
      return;
    }
    const slug = this.slug();
    this.submitting.set(true);
    this.errorKey.set(null);
    let key: string;
    try {
      const value = this.form.getRawValue();
      const offered = new Set(type.fields.map((f) => f.builtin));
      const fields: Record<string, unknown> = {};
      for (const entry of type.fields) {
        const field = formFieldOf(entry);
        if (!field) continue;
        const sent = apiValue(field, this.fieldControl(field).value);
        if (sent !== undefined) fields[field.fieldId] = sent;
      }
      const created = await this.api.invoke(submitPortalRequest, {
        slug,
        'Idempotency-Key': this.idempotencyKey,
        'Accept-Language': this.locale.language(),
        body: {
          requestTypeId: type.id,
          summary: value.summary.trim(),
          description: offered.has('description') && value.description ? value.description : undefined,
          priority: offered.has('priority') ? value.priority : undefined,
          dueDate: offered.has('due_date') && value.dueDate ? toLocalDate(value.dueDate) : undefined,
          fields,
        },
      });
      key = created.key;
    } catch (error) {
      const controls: Record<string, AbstractControl> = { ...this.form.controls };
      for (const [id, control] of Object.entries(this.fieldControls.controls)) controls[`fields.${id}`] = control;
      this.errorKey.set(placeApiErrors(error, controls));
      this.submitting.set(false);
      return;
    }
    // The request exists: files that fail are told on its page, where they can be attached again.
    const failedUploads: string[] = [];
    for (const file of this.files()) {
      try {
        await this.uploader.uploadToRequest(slug, key, file);
      } catch {
        failedUploads.push(file.name);
      }
    }
    const state: CreatedState = { failedUploads };
    await this.router.navigate(['/', slug, 'requests', key], { state: { ...state } });
  }
}
