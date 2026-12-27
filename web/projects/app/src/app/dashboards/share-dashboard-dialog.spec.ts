/**
 * Tests of the Share dialog of a dashboard (L14-US04), the API mocked at
 * the HTTP level and the real translations: shares listed; a member found
 * and shared with as editor; the whole organization; a role changed; a
 * share revoked; a refusal shown; closed once the member no longer sees
 * the dashboard; accessibility.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { signal } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { MatDialog } from '@angular/material/dialog';
import { Dashboard, DashboardShare, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { ShareDashboardDialog, ShareDashboardDialogData } from './share-dashboard-dialog';

const TEAM: DashboardShare = { id: 's1', target: 'team', targetId: 't1', name: 'Platform', role: 'viewer' };

function dashboard(shares: DashboardShare[], version = 3): Dashboard {
  return {
    id: 'd1',
    name: 'Platform steering',
    owner: { accountId: 'me', displayName: 'Lucas Bernard' },
    mine: true,
    access: 'owner',
    canEdit: true,
    canShare: true,
    canDelete: true,
    shares,
    gadgets: [],
    version,
  };
}

const CANDIDATES = [
  { target: 'member', id: 'm1', name: 'Camille Martin' },
  { target: 'group', id: 'g1', name: 'Steering committee' },
  { target: 'team', id: 't1', name: 'Platform' },
];

/** An arrow key on a closed select, as a keyboard sends it. */
function arrowDown(element: Element): void {
  const event = new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true, cancelable: true });
  Object.defineProperty(event, 'keyCode', { get: () => 40 });
  element.dispatchEvent(event);
}

describe('the Share dialog of a dashboard', () => {
  async function open(shares: DashboardShare[] = [TEAM]) {
    TestBed.configureTestingModule({
      providers: [provideApi(), provideHttpClientTesting(), provideI18nTesting(), provideMaterialDefaults()],
    });
    const http = TestBed.inject(HttpTestingController);
    const current = signal<Dashboard | null>(dashboard(shares));
    const data: ShareDashboardDialogData = {
      dashboard: current,
      write: async (op) => {
        const left = await op(current()!);
        if (left) current.set(left);
        return left;
      },
    };
    const ref = TestBed.inject(MatDialog).open(ShareDashboardDialog, { data });
    let closed = false;
    ref.afterClosed().subscribe(() => (closed = true));
    const settle = async () => {
      for (let i = 0; i < 4; i++) {
        await new Promise((resolve) => setTimeout(resolve, 20));
        TestBed.tick();
      }
    };
    const next = async (match: (r: TestRequest['request']) => boolean): Promise<TestRequest> => {
      for (let i = 0; i < 60; i++) {
        const [request] = http.match(match);
        if (request) return request;
        await new Promise((resolve) => setTimeout(resolve, 20));
        TestBed.tick();
      }
      throw new Error('no such request');
    };
    const dialog = () => document.querySelector('mat-dialog-container')!;
    const texts = (selector: string, root: ParentNode = dialog()) =>
      Array.from(root.querySelectorAll(selector)).map((e) => e.textContent?.replace(/\s+/g, ' ').trim());
    const click = async (element: Element | null | undefined) => {
      expect(element).toBeTruthy();
      (element as HTMLElement).click();
      await settle();
    };
    /** Types `value` in the search and answers its candidates' requests: the one for `value`. */
    const search = async (value: string, found = CANDIDATES) => {
      const input = dialog().querySelector<HTMLInputElement>('input.search')!;
      input.focus();
      if (value) {
        input.value = value;
        input.dispatchEvent(new Event('input'));
      }
      for (let i = 0; i < 60; i++) {
        await new Promise((resolve) => setTimeout(resolve, 20));
        TestBed.tick();
        const requests = http.match((r) => r.url === '/api/v1/dashboards/share-candidates');
        for (const request of requests) request.flush(found);
        const asked = requests.find((r) => (r.request.params.get('search') ?? '') === value);
        if (asked) {
          await settle();
          return asked;
        }
      }
      throw new Error(`no search for "${value}"`);
    };
    await settle();
    return { http, current, dialog, texts, click, search, next, settle, closed: () => closed };
  }

  afterEach(() => {
    TestBed.inject(MatDialog).closeAll();
    TestBed.inject(HttpTestingController).match(() => true);
  });

  it('lists the shares, and shares with a member found, as editor', async () => {
    const { dialog, texts, click, search, next, current } = await open();
    expect(dialog().querySelector('h2')?.textContent).toContain('Share “Platform steering”');
    expect(texts('.share .name')).toEqual(['the Platform team']);
    expect(await axeViolations(dialog() as HTMLElement)).toEqual([]);

    const request = await search('a');
    expect(request.request.params.get('search')).toBe('a');
    // The team already shared with is not offered again; the organization only without a search.
    expect(texts('mat-optgroup .mat-mdc-optgroup-label', document)).toEqual(['Members', 'Groups']);
    expect(texts('mat-option .mdc-list-item__primary-text', document)).toEqual(['Camille Martin', 'Steering committee']);
    await click(document.querySelectorAll('mat-option')[0]);
    expect(dialog().querySelector<HTMLInputElement>('input.search')?.value).toBe('Camille Martin');
    await click(dialog().querySelector('.role .mat-mdc-select-trigger'));
    await click(Array.from(document.querySelectorAll('mat-option')).find((o) => o.textContent?.includes('Can edit')));
    await click(dialog().querySelector('button.share-submit'));
    const added = await next((r) => r.url === '/api/v1/dashboards/d1/shares' && r.method === 'POST');
    expect(added.request.headers.get('If-Match')).toBe('"3"');
    expect(added.request.body).toEqual({ target: 'member', targetId: 'm1', role: 'editor' });
    added.flush(dashboard([TEAM, { id: 's2', target: 'member', targetId: 'm1', name: 'Camille Martin', role: 'editor' }], 4));
    await new Promise((resolve) => setTimeout(resolve, 50));
    TestBed.tick();
    expect(current()?.version).toBe(4);
    expect(texts('.share .name')).toEqual(['the Platform team', 'Camille Martin']);
    expect(dialog().querySelector<HTMLInputElement>('input.search')?.value).toBe('');
    expect(dialog().querySelector<HTMLButtonElement>('button.share-submit')?.disabled).toBe(true);
  });

  it('shares with the whole organization', async () => {
    const { dialog, click, search, next } = await open([]);
    expect(dialog().querySelector('.none')?.textContent).toContain('Not shared yet');
    await search('');
    await click(document.querySelector('mat-option.organization'));
    await click(dialog().querySelector('button.share-submit'));
    const added = await next((r) => r.url === '/api/v1/dashboards/d1/shares' && r.method === 'POST');
    expect(added.request.body).toEqual({ target: 'organization', role: 'viewer' });
  });

  it('changes the role of a share and revokes one', async () => {
    const { dialog, texts, click, next, settle } = await open();
    await click(dialog().querySelector('.share-role .mat-mdc-select-trigger'));
    await click(Array.from(document.querySelectorAll('mat-option')).find((o) => o.textContent?.includes('Can edit')));
    const changed = await next((r) => r.url === '/api/v1/dashboards/d1/shares/s1' && r.method === 'PUT');
    expect(changed.request.body).toEqual({ role: 'editor' });
    changed.flush(dashboard([{ ...TEAM, role: 'editor' }], 4));
    await settle();
    expect(dialog().querySelector('.share-role mat-select')?.getAttribute('aria-label')).toBe('Role of the Platform team');
    expect(texts('.share-role .mat-mdc-select-value')).toEqual(['Can edit']);

    const revoke = dialog().querySelector('.share .revoke');
    expect(revoke?.getAttribute('aria-label')).toBe('Stop sharing with the Platform team');
    await click(revoke);
    const removed = await next((r) => r.url === '/api/v1/dashboards/d1/shares/s1' && r.method === 'DELETE');
    expect(removed.request.headers.get('If-Match')).toBe('"4"');
    removed.flush(dashboard([], 5));
    await settle();
    expect(texts('.share')).toEqual([]);
  });

  // An arrow key on the closed list saved a role at each press (RGAA 7.4, L17-US04).
  it('opens the role of a share on an arrow key instead of saving it', async () => {
    const { http, dialog, settle } = await open();
    arrowDown(dialog().querySelector('.share-role mat-select')!);
    await settle();
    http.expectNone((request) => request.method === 'PUT');
    expect(dialog().querySelector('.share-role mat-select')?.getAttribute('aria-expanded')).toBe('true');
  });

  it('shows a refusal, and closes once the member no longer sees the dashboard', async () => {
    const { dialog, click, next, settle, closed } = await open();
    await click(dialog().querySelector('.share .revoke'));
    (await next((r) => r.method === 'DELETE')).flush(
      { code: 'forbidden', status: 403, title: 'Forbidden' },
      { status: 403, statusText: 'Forbidden' },
    );
    await settle();
    expect(dialog().querySelector('.error[role="alert"]')?.textContent?.trim()).toBeTruthy();
    expect(closed()).toBe(false);
    await click(dialog().querySelector('.share .revoke'));
    (await next((r) => r.method === 'DELETE')).flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    expect(closed()).toBe(true);
  });
});
