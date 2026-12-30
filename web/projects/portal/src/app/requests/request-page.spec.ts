/**
 * Tests of a request of the requester (L13-US03), the API mocked at the
 * HTTP level and the real translations: its public status, description,
 * public comments (theirs told apart) and files (clean ones downloadable);
 * a reply posted, or refused; files attached, one failing; files the form
 * could not attach; a request out of reach; a visitor without an account;
 * accessibility.
 */
import { HttpTestingController } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { By } from '@angular/platform-browser';
import { axeViolations } from 'ui/testing';

import { SIGNED_OUT, SITE, openPortal, problem } from '../testing/portal-harness';
import { RequestPage } from './request-page';

const URL = '/api/v1/portal/it-support/requests/SUP-7';
const DOC = { type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'Thanks!' }] }] };

const REQUEST = {
  key: 'SUP-7',
  summary: 'Mail is down',
  descriptionHtml: '<p>Since 9am.</p>',
  status: { label: 'In progress', category: 'in_progress' },
  createdAt: '2026-12-08T09:00:00Z',
  updatedAt: '2026-12-08T10:00:00Z',
  comments: [
    { id: 'c1', author: 'IT team', mine: false, html: '<p>We are on it.</p>', createdAt: '2026-12-08T09:30:00Z' },
    { id: 'c2', author: 'Marie Roche', mine: true, html: '<p>Thank you.</p>', createdAt: '2026-12-08T09:40:00Z' },
  ],
  attachments: [
    { id: 'a1', name: 'screen.png', size: 2048, mediaType: 'image/png', status: 'clean', mine: true, createdAt: '2026-12-08T09:00:00Z' },
    { id: 'a2', name: 'log.txt', size: 12, mediaType: 'text/plain', status: 'scanning', mine: true, createdAt: '2026-12-08T09:01:00Z' },
  ],
};

async function openRequest(site: object = SITE, url = '/it-support/requests/SUP-7') {
  const portal = await openPortal(url);
  await portal.respond('GET', '/api/v1/portal/it-support', site);
  const main = () => portal.element.querySelector('main')!;
  const page = () => portal.fixture.debugElement.query(By.directive(RequestPage)).componentInstance as RequestPage;
  const click = async (selector: string) => {
    main().querySelector<HTMLElement>(selector)!.click();
    await portal.settle();
  };
  return { ...portal, main, page, click };
}

describe('RequestPage', () => {
  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('shows the request with its public status, description, comments and files', async () => {
    const { respond, text, main, element } = await openRequest();
    const read = await respond('GET', URL, REQUEST);
    expect(read.request.headers.get('Accept-Language')).toBe('en');
    expect(text('main h1')).toBe('Mail is down');
    expect(text('main .eyebrow')).toMatch(/^SUP-7 · sent on /);
    expect(text('main ui-status-chip')).toBe('Status: In progress');
    expect(main().querySelector('ui-status-chip .chip')?.getAttribute('data-category')).toBe('progress');
    expect(text('main #description-title + ui-rich-text')).toBe('Since 9am.');
    const comments = Array.from(main().querySelectorAll('.comment')).map((c) => [c.querySelector('.author')?.textContent?.trim(), c.querySelector('ui-rich-text')?.textContent?.trim(), c.classList.contains('mine')]);
    expect(comments).toEqual([
      ['IT team', 'We are on it.', false],
      ['You', 'Thank you.', true],
    ]);
    const files = Array.from(main().querySelectorAll('.side .file')).map((f) => Array.from(f.children).map((part) => part.textContent?.trim()));
    expect(files).toEqual([
      ['draft', 'screen.png', '2 kB'],
      ['draft', 'log.txt', 'Scanning', '12 bytes'],
    ]);
    expect(main().querySelector('.side .help')?.textContent).toContain('The team that handles your request sees the files you add.');
    expect(main().querySelector('.side a.file-name')?.getAttribute('href')).toBe('/api/v1/portal/it-support/requests/SUP-7/attachments/a1/content');
    expect(main().querySelectorAll('.side a.file-name')).toHaveLength(1);
    expect(document.title).toBe('Request · Request portal');
    expect(await axeViolations(element)).toEqual([]);
  });

  it('posts a reply, then shows the request again; says why a reply is refused', async () => {
    const { respond, click, page, text } = await openRequest();
    await respond('GET', URL, { ...REQUEST, comments: [] });
    expect(text('main .comments + .reply, main .empty')).toBe('No message yet.');

    // Nothing written: nothing sent.
    await click('button.send');
    expect(text('main .reply [role="alert"]')).toBe('This field is required.');

    page()['reply'].setValue(DOC);
    await click('button.send');
    const refused = await respond('POST', `${URL}/comments`, problem(400, 'validation_failed', [{ field: 'content', code: 'mentions_not_allowed' }]), 400);
    expect(refused.request.body).toEqual({ content: DOC });
    expect(text('main .reply [role="alert"]')).toBe('Mentions are not allowed here.');
    expect(page()['reply'].value).toEqual(DOC);

    await click('button.send');
    await respond('POST', `${URL}/comments`, { id: 'c3', author: 'Marie Roche', mine: true, html: '<p>Thanks!</p>', createdAt: '2026-12-08T11:00:00Z' }, 201);
    expect(page()['reply'].value).toBeNull();
    expect(text('main .reply [role="alert"]')).toBeUndefined();
    await respond('GET', URL, { ...REQUEST, comments: [{ id: 'c3', author: 'Marie Roche', mine: true, html: '<p>Thanks!</p>', createdAt: '2026-12-08T11:00:00Z' }] });
    expect(text('main .comment ui-rich-text')).toBe('Thanks!');
  });

  it('attaches files to the request, telling which could not be', async () => {
    const { respond, main, settle, text } = await openRequest();
    await respond('GET', URL, REQUEST);
    const picker = main().querySelector<HTMLInputElement>('.side input[type="file"]')!;
    Object.defineProperty(picker, 'files', { value: [new File(['abc'], 'big.iso'), new File(['ok'], 'note.txt')], configurable: true });
    picker.dispatchEvent(new Event('change'));
    await settle();
    await respond('POST', `${URL}/attachments`, problem(413, 'attachment.too_large'), 413);
    const attachment = { id: 'a3', name: 'note.txt', size: 2, mediaType: 'text/plain', status: 'pending', mine: true, createdAt: '2026-12-08T11:00:00Z' };
    await respond('POST', `${URL}/attachments`, { attachment, uploadUrl: '/upload/a3' }, 201);
    await respond('PUT', '/upload/a3', '');
    await respond('POST', `${URL}/attachments/a3/uploaded`, { ...attachment, status: 'scanning' });
    await respond('GET', URL, { ...REQUEST, attachments: [...REQUEST.attachments, { ...attachment, status: 'scanning' }] });
    expect(text('main .side [role="alert"]')).toMatch(/^Not attached: big\.iso\./);
    expect(main().querySelectorAll('.side .file')).toHaveLength(3);
  });

  it('says which files the form could not attach', async () => {
    const portal = await openPortal('/it-support');
    await portal.respond('GET', '/api/v1/portal/it-support', SITE);
    await portal.respond('GET', '/api/v1/portal/it-support/request-types', { items: [] });
    await portal.router.navigate(['/it-support/requests/SUP-7'], { state: { failedUploads: ['big.iso'] } });
    await portal.settle();
    await portal.respond('GET', URL, REQUEST);
    expect(portal.text('main .side [role="alert"]')).toBe('Not attached: big.iso.');
  });

  it('says when the request is out of reach', async () => {
    const { respond, text, element } = await openRequest();
    await respond('GET', URL, problem(404, 'not_found'), 404);
    expect(text('main [aria-level="1"]')).toBe('Request not found');
    expect(await axeViolations(element)).toEqual([]);
  });

  it('asks a visitor without an account to sign in, coming back to the request', async () => {
    const { main } = await openRequest(SIGNED_OUT);
    expect(main().querySelector('ui-empty-state a')?.getAttribute('href')).toBe('/it-support/sign-in?returnUrl=%2Fit-support%2Frequests%2FSUP-7');
  });
});
