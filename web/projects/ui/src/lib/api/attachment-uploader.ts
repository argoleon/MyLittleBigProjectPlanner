import { XhrFactory } from '@angular/common';
import { HttpBackend, HttpClient, HttpEventType, HttpXhrBackend } from '@angular/common/http';
import { Injectable, InjectionToken, inject } from '@angular/core';
import { filter, lastValueFrom, tap } from 'rxjs';

import { Api } from './generated/api';
import { completeIssueAttachment } from './generated/fn/issues/complete-issue-attachment';
import { createIssueAttachment } from './generated/fn/issues/create-issue-attachment';
import { completePortalLogo } from './generated/fn/portals/complete-portal-logo';
import { completePortalRequestAttachment } from './generated/fn/portals/complete-portal-request-attachment';
import { createPortalLogo } from './generated/fn/portals/create-portal-logo';
import { createPortalRequestAttachment } from './generated/fn/portals/create-portal-request-attachment';
import { IssueAttachment } from './generated/models/issue-attachment';
import { PortalAttachment } from './generated/models/portal-attachment';
import { PortalLogo } from './generated/models/portal-logo';

/**
 * The HTTP backend of uploads to the storage: XMLHttpRequest, the only one
 * that reports upload progress (the API itself goes through `fetch`).
 * Tests provide the testing backend instead.
 */
export const UPLOAD_BACKEND = new InjectionToken<HttpBackend>('UPLOAD_BACKEND', {
  providedIn: 'root',
  factory: () => new HttpXhrBackend(inject(XhrFactory)),
});

/** The file could not be sent to the storage (network, refused). */
export class UploadFailed extends Error {
  constructor(readonly status: number) {
    super(`upload failed (${status})`);
    this.name = 'UploadFailed';
  }
}

/**
 * Attaches files to tickets (L05-US05): announces the file to the API,
 * sends it straight to the storage with the presigned URL the API gives
 * (same origin, no API in between), then tells the API it is there, which
 * queues its antivirus scan.
 *
 * The upload goes without the application's interceptors: no session nor
 * CSRF header reaches the storage, the signature of the URL is the only
 * credential.
 */
@Injectable({ providedIn: 'root' })
export class AttachmentUploader {
  private readonly api = inject(Api);
  private readonly storage = new HttpClient(inject(UPLOAD_BACKEND));

  /**
   * Attaches `file` to the ticket `issueId`; `progress` hears the share
   * sent, from 0 to 1. Fails with an `ApiProblem` (too large, over quota…)
   * or an {@link UploadFailed}.
   */
  async upload(issueId: string, file: File, progress: (sent: number) => void = () => undefined): Promise<IssueAttachment> {
    const announced = await this.api.invoke(createIssueAttachment, {
      idOrKey: issueId,
      body: { name: file.name, size: file.size, mediaType: file.type || undefined },
    });
    await this.send(announced.uploadUrl, file, progress);
    return this.api.invoke(completeIssueAttachment, { idOrKey: issueId, attachmentId: announced.attachment.id });
  }

  /**
   * Attaches `file` to the request `key` of the requester signed in on the
   * portal `slug` (L13-US03), the same way.
   */
  async uploadToRequest(slug: string, key: string, file: File, progress: (sent: number) => void = () => undefined): Promise<PortalAttachment> {
    const announced = await this.api.invoke(createPortalRequestAttachment, {
      slug,
      key,
      body: { name: file.name, size: file.size, mediaType: file.type || undefined },
    });
    await this.send(announced.uploadUrl, file, progress);
    return this.api.invoke(completePortalRequestAttachment, { slug, key, attachmentId: announced.attachment.id });
  }

  /**
   * Uploads `file` as a logo of the portal `portalId` (L13-US07), the same
   * way: the logo answered is being scanned, and shows on the portal once
   * clean and chosen in its appearance.
   */
  async uploadPortalLogo(portalId: string, file: File): Promise<PortalLogo> {
    const announced = await this.api.invoke(createPortalLogo, { id: portalId, body: { size: file.size, mediaType: file.type } });
    await this.send(announced.uploadUrl, file, () => undefined);
    return this.api.invoke(completePortalLogo, { id: portalId, logoId: announced.logo.id });
  }

  /** Sends `file` to the storage at the presigned `url`. */
  private async send(url: string, file: File, progress: (sent: number) => void): Promise<void> {
    progress(0);
    try {
      await lastValueFrom(
        this.storage.put(url, file, { observe: 'events', reportProgress: true, responseType: 'text' }).pipe(
          tap((event) => {
            if (event.type === HttpEventType.UploadProgress && event.total) progress(event.loaded / event.total);
          }),
          filter((event) => event.type === HttpEventType.Response),
        ),
      );
    } catch (error) {
      throw new UploadFailed((error as { status?: number }).status ?? 0);
    }
    progress(1);
  }
}
