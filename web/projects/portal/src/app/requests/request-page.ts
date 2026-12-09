import { Component, inject, input, resource, signal, untracked } from '@angular/core';
import { FormControl, ReactiveFormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { Router, RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  AttachmentUploader,
  EmptyState,
  ErrorState,
  InstantPipe,
  LocaleService,
  PortalAttachment,
  RichText,
  StatusChip,
  commentPortalRequest,
  downloadPortalRequestAttachment,
  errorTranslationKey,
  fieldErrorTranslationKey,
  formatFileSize,
  getPortalRequest,
  isApiProblem,
} from 'ui';
import { RichTextDoc, RichTextEditor } from 'ui/rich-text';

import { CurrentPortal, chipCategory } from '../current-portal';
import { CreatedState } from './request-form-page';

/** The translation key of a failure to comment or attach: on the content, or as a whole. */
function failureKey(error: unknown): string {
  if (!isApiProblem(error)) return errorTranslationKey('unknown');
  const onContent = error.fieldErrors.find((e) => e.field === 'content');
  return onContent ? fieldErrorTranslationKey(onContent.code) : error.translationKey;
}

/**
 * A request of the requester (L13-US03, mockup 24): its status as
 * requesters see it, what they wrote, the files attached (downloadable once
 * the antivirus found them clean), and the public comments of the team and
 * the requester, who may reply and attach files, even once it is done.
 */
@Component({
  selector: 'portal-request-page',
  imports: [
    EmptyState,
    ErrorState,
    InstantPipe,
    MatButtonModule,
    MatIconModule,
    MatProgressBarModule,
    ReactiveFormsModule,
    RichText,
    RichTextEditor,
    RouterLink,
    StatusChip,
    TranslocoPipe,
  ],
  styleUrl: './request-page.scss',
  templateUrl: './request-page.html',
})
export class RequestPage {
  /** Slug of the portal, from the parent route. */
  readonly slug = input.required<string>();
  /** Key of the request (`SUP-7`), from the route. */
  readonly key = input.required<string>();

  private readonly api = inject(Api);
  private readonly uploader = inject(AttachmentUploader);
  private readonly locale = inject(LocaleService);
  protected readonly portal = inject(CurrentPortal);

  protected readonly request = resource({
    params: () => (this.portal.viewer() ? { slug: this.slug(), key: this.key(), language: this.locale.language() } : undefined),
    loader: ({ params }) => this.api.invoke(getPortalRequest, { slug: params.slug, key: params.key, 'Accept-Language': params.language }),
  });
  protected readonly notFound = () => {
    const error = this.request.error();
    return isApiProblem(error) && error.status === 404;
  };

  /** Files the form that created the request could not attach. */
  protected readonly failedUploads = signal<readonly string[]>(
    untracked(() => ((inject(Router).currentNavigation()?.extras.state ?? {}) as CreatedState).failedUploads ?? []),
  );

  protected readonly reply = new FormControl<RichTextDoc | null>(null);
  protected readonly sending = signal(false);
  protected readonly replyErrorKey = signal<string | null>(null);
  protected readonly uploading = signal(false);
  protected readonly uploadErrorKey = signal<string | null>(null);

  protected category(category: Parameters<typeof chipCategory>[0]) {
    return chipCategory(category);
  }

  protected size(bytes: number): string {
    return formatFileSize(bytes, this.locale.formattingLocale());
  }

  /** Where a clean file downloads from (the API redirects to the storage). */
  protected downloadHref(attachment: PortalAttachment): string {
    return downloadPortalRequestAttachment.PATH.replace('{slug}', encodeURIComponent(this.slug()))
      .replace('{key}', encodeURIComponent(this.key()))
      .replace('{attachmentId}', encodeURIComponent(attachment.id));
  }

  protected async send(): Promise<void> {
    const content = this.reply.value;
    if (!content) {
      this.replyErrorKey.set('errors.field.required');
      return;
    }
    this.sending.set(true);
    this.replyErrorKey.set(null);
    try {
      await this.api.invoke(commentPortalRequest, { slug: this.slug(), key: this.key(), body: { content } });
      this.reply.reset(null);
      this.request.reload();
    } catch (error) {
      this.replyErrorKey.set(failureKey(error));
    } finally {
      this.sending.set(false);
    }
  }

  protected async attach(input: HTMLInputElement): Promise<void> {
    const files = Array.from(input.files ?? []);
    input.value = '';
    if (files.length === 0) return;
    this.uploading.set(true);
    this.uploadErrorKey.set(null);
    this.failedUploads.set([]);
    const failed: string[] = [];
    for (const file of files) {
      try {
        await this.uploader.uploadToRequest(this.slug(), this.key(), file);
      } catch (error) {
        failed.push(file.name);
        this.uploadErrorKey.set(isApiProblem(error) ? failureKey(error) : 'issue.attachments.uploadFailed');
      }
    }
    this.failedUploads.set(failed);
    this.uploading.set(false);
    this.request.reload();
  }
}
