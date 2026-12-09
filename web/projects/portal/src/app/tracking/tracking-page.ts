import { Component, inject, input, resource, signal } from '@angular/core';
import { FormControl, ReactiveFormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  EmptyState,
  ErrorState,
  InstantPipe,
  LEAVE_APPLICATION,
  LocaleService,
  PortalAttachment,
  RichText,
  StatusChip,
  commentTrackedRequest,
  downloadTrackedRequestAttachment,
  errorTranslationKey,
  fieldErrorTranslationKey,
  formatFileSize,
  getTrackedRequest,
  isApiProblem,
} from 'ui';
import { RichTextDoc, RichTextEditor } from 'ui/rich-text';

import { chipCategory } from '../current-portal';

/** The translation key of a failure: on the content, or as a whole. */
function failureKey(error: unknown): string {
  if (!isApiProblem(error)) return errorTranslationKey('unknown');
  const onContent = error.fieldErrors.find((e) => e.field === 'content');
  return onContent ? fieldErrorTranslationKey(onContent.code) : error.translationKey;
}

/**
 * The page of an emailed tracking link (L13-US05), `/<slug>/track?token=…`:
 * the one request sent without an account, as its requester sees it
 * (public status, description, public comments, clean files), and a reply.
 * Outside the portal's page: the link works without an account, whatever
 * the portal asks of visitors. The token is sent in request bodies only.
 */
@Component({
  selector: 'portal-tracking-page',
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
    StatusChip,
    TranslocoPipe,
  ],
  styleUrl: '../requests/request-page.scss',
  templateUrl: './tracking-page.html',
})
export class TrackingPage {
  /** Slug of the portal, from the route. */
  readonly slug = input.required<string>();
  /** Token of the emailed link (query parameter). */
  readonly token = input<string>();

  private readonly api = inject(Api);
  private readonly locale = inject(LocaleService);
  private readonly leave = inject(LEAVE_APPLICATION);

  protected readonly tracked = resource({
    params: () => {
      const token = this.token();
      return token ? { slug: this.slug(), token, language: this.locale.language() } : undefined;
    },
    loader: ({ params }) =>
      this.api.invoke(getTrackedRequest, {
        slug: params.slug,
        'Accept-Language': params.language,
        body: { token: params.token },
      }),
  });
  /** No token, or one the API refuses. */
  protected readonly invalid = () => {
    const error = this.tracked.error();
    return !this.token() || (isApiProblem(error) && error.code === 'portal.tracking_link_invalid');
  };

  protected readonly reply = new FormControl<RichTextDoc | null>(null);
  protected readonly sending = signal(false);
  protected readonly replyErrorKey = signal<string | null>(null);
  protected readonly downloadErrorKey = signal<string | null>(null);

  protected category(category: Parameters<typeof chipCategory>[0]) {
    return chipCategory(category);
  }

  protected size(bytes: number): string {
    return formatFileSize(bytes, this.locale.formattingLocale());
  }

  /** The token cannot travel in a link: the API gives the file's address. */
  protected async download(attachment: PortalAttachment): Promise<void> {
    const token = this.token();
    if (!token) return;
    this.downloadErrorKey.set(null);
    try {
      const link = await this.api.invoke(downloadTrackedRequestAttachment, {
        slug: this.slug(),
        attachmentId: attachment.id,
        body: { token },
      });
      this.leave(link.url);
    } catch (error) {
      this.downloadErrorKey.set(failureKey(error));
    }
  }

  protected async send(): Promise<void> {
    const token = this.token();
    const content = this.reply.value;
    if (!token) return;
    if (!content) {
      this.replyErrorKey.set('errors.field.required');
      return;
    }
    this.sending.set(true);
    this.replyErrorKey.set(null);
    try {
      await this.api.invoke(commentTrackedRequest, { slug: this.slug(), body: { token, content } });
      this.reply.reset(null);
      this.tracked.reload();
    } catch (error) {
      this.replyErrorKey.set(failureKey(error));
    } finally {
      this.sending.set(false);
    }
  }
}
