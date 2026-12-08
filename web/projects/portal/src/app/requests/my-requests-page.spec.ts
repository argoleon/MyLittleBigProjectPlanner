/**
 * Tests of My requests (L13-US03), the API mocked at the HTTP level and the
 * real translations: the requests of the requester with their public
 * status, each opening its page; more loaded after the first page; none
 * yet; a visitor without an account asked to sign in; accessibility.
 */
import { HttpTestingController } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { axeViolations } from 'ui/testing';

import { SIGNED_OUT, SITE, openPortal, problem } from '../testing/portal-harness';

const LIST = '/api/v1/portal/it-support/requests?limit=50';

function summary(key: string, summary: string, label: string, category: string) {
  return { key, summary, status: { label, category }, createdAt: '2026-12-01T09:00:00Z', updatedAt: '2026-12-02T10:30:00Z' };
}

async function openList(site: object = SITE) {
  const portal = await openPortal('/it-support/requests');
  await portal.respond('GET', '/api/v1/portal/it-support', site);
  const rows = () =>
    Array.from(portal.element.querySelectorAll('main tr[mat-row]')).map((row) =>
      Array.from(row.querySelectorAll('td')).map((cell) => cell.textContent?.replace(/\s+/g, ' ').trim()),
    );
  return { ...portal, rows };
}

describe('MyRequestsPage', () => {
  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('lists the requests of the requester with the status they may see, each opening its page', async () => {
    const { respond, rows, element, text } = await openList();
    const listed = await respond('GET', LIST, {
      items: [summary('SUP-9', 'VPN refused', 'In progress', 'in_progress'), summary('SUP-7', 'Mail is down', 'Resolved', 'done')],
      nextCursor: null,
    });
    expect(listed.request.headers.get('Accept-Language')).toBe('en');
    expect(text('main h1')).toBe('My requests');
    expect(document.title).toBe('My requests · Request portal');
    expect(rows().map((row) => row.slice(0, 3))).toEqual([
      ['SUP-9', 'VPN refused', 'Status: In progress'],
      ['SUP-7', 'Mail is down', 'Status: Resolved'],
    ]);
    expect(Array.from(element.querySelectorAll('main ui-status-chip .chip')).map((c) => c.getAttribute('data-category'))).toEqual(['progress', 'done']);
    expect(Array.from(element.querySelectorAll('main a.request-key')).map((a) => a.getAttribute('href'))).toEqual([
      '/it-support/requests/SUP-9',
      '/it-support/requests/SUP-7',
    ]);
    expect(element.querySelector('main button.more')).toBeNull();
    expect(await axeViolations(element)).toEqual([]);
  });

  it('loads the requests after the first page', async () => {
    const { respond, rows, element, settle, text } = await openList();
    await respond('GET', LIST, { items: [summary('SUP-9', 'VPN refused', 'Received', 'todo')], nextCursor: 'c2' });
    (element.querySelector('main button.more') as HTMLButtonElement).click();
    await settle();
    await respond('GET', `${LIST}&cursor=c2`, problem(500, 'internal'), 500);
    expect(text('main .load-error')).toBeTruthy();
    (element.querySelector('main button.more') as HTMLButtonElement).click();
    await settle();
    await respond('GET', `${LIST}&cursor=c2`, { items: [summary('SUP-7', 'Mail is down', 'Received', 'todo')], nextCursor: null });
    expect(rows().map((row) => row[0])).toEqual(['SUP-9', 'SUP-7']);
    expect(element.querySelector('main button.more')).toBeNull();
    expect(element.querySelector('main .load-error')).toBeNull();
  });

  it('says when there is no request yet, offering to submit one', async () => {
    const { respond, text, element } = await openList();
    await respond('GET', LIST, { items: [], nextCursor: null });
    expect(text('main ui-empty-state [role="heading"]')).toBe('No request yet');
    expect(element.querySelector('main .heading a')?.getAttribute('href')).toBe('/it-support');
  });

  it('asks a visitor without an account to sign in, coming back to their requests', async () => {
    const { element } = await openList(SIGNED_OUT);
    expect(element.querySelector('main table')).toBeNull();
    expect(element.querySelector('main ui-empty-state a')?.getAttribute('href')).toBe('/it-support/sign-in?returnUrl=%2Fit-support%2Frequests');
    expect(await axeViolations(element)).toEqual([]);
  });
});
