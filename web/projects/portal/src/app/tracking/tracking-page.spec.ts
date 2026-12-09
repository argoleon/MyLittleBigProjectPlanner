/**
 * Tests of the tracking page (L13-US05), the API mocked at the HTTP level
 * and the real translations: the request a tracking link opens, its token
 * sent in request bodies only; a reply; a clean file downloaded through
 * the address the API gives; a link missing, tampered with or revoked;
 * accessibility.
 */
import { HttpTestingController } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { By } from '@angular/platform-browser';
import { axeViolations } from 'ui/testing';

import { openPortal, problem } from '../testing/portal-harness';
import { TrackingPage } from './tracking-page';

const URL = '/api/v1/portal/it-support/tracking';
const TOKEN = 'abcDEF123_-';
const DOC = {
  type: 'doc',
  content: [{ type: 'paragraph', content: [{ type: 'text', text: 'Any news?' }] }],
};

const TRACKED = {
  email: 'm.roche@client.example',
  request: {
    key: 'SUP-7',
    summary: 'Mail is down',
    descriptionHtml: '<p>Since 9am.</p>',
    status: { label: 'Received', category: 'todo' },
    createdAt: '2026-12-08T09:00:00Z',
    updatedAt: '2026-12-08T10:00:00Z',
    comments: [
      {
        id: 'c1',
        author: 'IT team',
        mine: false,
        html: '<p>We are on it.</p>',
        createdAt: '2026-12-08T09:30:00Z',
      },
      {
        id: 'c2',
        author: 'm.roche@client.example',
        mine: true,
        html: '<p>Thank you.</p>',
        createdAt: '2026-12-08T09:40:00Z',
      },
    ],
    attachments: [
      {
        id: 'a1',
        name: 'fix.pdf',
        size: 2048,
        mediaType: 'application/pdf',
        status: 'clean',
        mine: false,
        createdAt: '2026-12-08T09:00:00Z',
      },
      {
        id: 'a2',
        name: 'log.txt',
        size: 12,
        mediaType: 'text/plain',
        status: 'scanning',
        mine: false,
        createdAt: '2026-12-08T09:01:00Z',
      },
    ],
  },
};

async function openTracking(url = `/it-support/track?token=${TOKEN}`) {
  const portal = await openPortal(url);
  const main = () => portal.element.querySelector('main')!;
  const page = () =>
    portal.fixture.debugElement.query(By.directive(TrackingPage)).componentInstance as TrackingPage;
  const click = async (selector: string) => {
    main().querySelector<HTMLElement>(selector)!.click();
    await portal.settle();
  };
  return { ...portal, main, page, click };
}

describe('TrackingPage', () => {
  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('shows the request of the link, its token sent in the body only', async () => {
    const { respond, text, main, element, http } = await openTracking();
    const read = await respond('POST', URL, TRACKED);
    expect(read.request.body).toEqual({ token: TOKEN });
    expect(read.request.headers.get('Accept-Language')).toBe('en');
    // The portal itself is not asked for: the link works whatever it asks of visitors.
    http.expectNone('/api/v1/portal/it-support');
    expect(text('main h1')).toBe('Mail is down');
    expect(text('main .eyebrow')).toMatch(/^SUP-7 · sent on /);
    expect(text('main ui-status-chip')).toBe('Status: Received');
    expect(text('main .following')).toBe('You follow this request as m.roche@client.example.');
    const comments = Array.from(main().querySelectorAll('.comment')).map((c) => [
      c.querySelector('.author')?.textContent?.trim(),
      c.classList.contains('mine'),
    ]);
    expect(comments).toEqual([
      ['IT team', false],
      ['You', true],
    ]);
    expect(main().querySelectorAll('.side button.download')).toHaveLength(1);
    expect(text('.side .file:nth-child(2) .file-status')).toBe('Scanning');
    expect(main().querySelector('input[type="file"]')).toBeNull();
    expect(document.title).toBe('Request tracking · Request portal');
    expect(await axeViolations(element)).toEqual([]);
  });

  it('posts a reply with the token, then shows the request again; says why one is refused', async () => {
    const { respond, click, page, text } = await openTracking();
    await respond('POST', URL, TRACKED);
    await click('button.send');
    expect(text('main .reply [role="alert"]')).toBe('This field is required.');

    page()['reply'].setValue(DOC);
    await click('button.send');
    const sent = await respond(
      'POST',
      `${URL}/comments`,
      {
        id: 'c3',
        author: null,
        mine: true,
        html: '<p>Any news?</p>',
        createdAt: '2026-12-08T11:00:00Z',
      },
      201,
    );
    expect(sent.request.body).toEqual({ token: TOKEN, content: DOC });
    await respond('POST', URL, TRACKED);
    expect(page()['reply'].value).toBeNull();

    page()['reply'].setValue(DOC);
    await click('button.send');
    await respond('POST', `${URL}/comments`, problem(403, 'portal.tracking_link_invalid'), 403);
    expect(text('main .reply [role="alert"]')).toBe(
      'This tracking link is invalid or no longer valid.',
    );
  });

  it('downloads a clean file from the address the API gives', async () => {
    const { respond, click, left, text } = await openTracking();
    await respond('POST', URL, TRACKED);
    await click('.side button.download');
    const asked = await respond('POST', `${URL}/attachments/a1/content`, {
      url: '/mlbpp-attachments/a1?signature=s',
    });
    expect(asked.request.body).toEqual({ token: TOKEN });
    expect(left).toEqual(['/mlbpp-attachments/a1?signature=s']);

    await click('.side button.download');
    await respond('POST', `${URL}/attachments/a1/content`, problem(404, 'not_found'), 404);
    expect(text('.side [role="alert"]')).toBeTruthy();
  });

  it('says when the link is tampered with or revoked, and when it has no token', async () => {
    const tampered = await openTracking();
    await tampered.respond('POST', URL, problem(403, 'portal.tracking_link_invalid'), 403);
    expect(tampered.text('main [aria-level="1"]')).toBe('Invalid tracking link');
    expect(await axeViolations(tampered.element)).toEqual([]);
    TestBed.inject(HttpTestingController).verify();
    TestBed.resetTestingModule();

    const missing = await openTracking('/it-support/track');
    missing.http.expectNone(URL);
    expect(missing.text('main [aria-level="1"]')).toBe('Invalid tracking link');
  });

  it('offers to try again when the API cannot be reached', async () => {
    const { respond, main } = await openTracking();
    await respond('POST', URL, problem(500, 'internal'), 500);
    expect(main().querySelector('ui-error-state')).not.toBeNull();
  });
});
