/**
 * Tests of the "My tickets" gadget (L14-US01), the API mocked at the HTTP
 * level and the real translations: the gadget's query run, its tickets
 * opening each ticket and the whole list in the search; none; a failure.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { MY_TICKETS_SHOWN, MyTicketsGadget } from './my-tickets-gadget';

const QUERY = 'assignee = currentUser() AND statusCategory != done ORDER BY priority DESC, updated DESC';

describe('the My tickets gadget', () => {
  async function render() {
    TestBed.configureTestingModule({
      providers: [provideRouter([]), provideApi(), provideHttpClientTesting(), provideI18nTesting(), provideMaterialDefaults()],
    });
    const http = TestBed.inject(HttpTestingController);
    const fixture = TestBed.createComponent(MyTicketsGadget);
    fixture.componentRef.setInput('query', QUERY);
    document.body.appendChild(fixture.nativeElement);
    const settle = async () => {
      for (let i = 0; i < 3; i++) {
        await new Promise((resolve) => setTimeout(resolve, 20));
        TestBed.tick();
      }
    };
    await settle();
    let search: TestRequest | undefined;
    for (let i = 0; i < 50 && !search; i++) {
      [search] = http.match((r) => r.url === '/api/v1/search');
      if (!search) await new Promise((resolve) => setTimeout(resolve, 20));
    }
    const page = () => fixture.nativeElement as HTMLElement;
    return { search: search!, page, settle };
  }

  it('runs its query and lists the tickets, each opening its ticket', async () => {
    const { search, page, settle } = await render();
    expect(search.request.method).toBe('POST');
    expect(search.request.body).toEqual({ query: QUERY, limit: MY_TICKETS_SHOWN, fields: ['key', 'summary', 'status'] });
    search.flush({
      items: [
        { id: 'i1', key: 'PLAT-176', summary: 'Directory runbook', status: { key: 'todo', label: 'To do', category: 'todo' } },
        { id: 'i2', key: 'PLAT-150', summary: 'OIDC milestone', status: { key: 'in_review', label: 'In review', category: 'in_progress' } },
      ],
      nextCursor: null,
      total: 24,
    });
    await settle();
    const rows = Array.from(page().querySelectorAll('.ticket'));
    const part = (selector: string) => rows.map((r) => r.querySelector(selector)?.textContent?.replace(/\s+/g, ' ').trim());
    expect(part('.key')).toEqual(['PLAT-176', 'PLAT-150']);
    expect(part('.summary')).toEqual(['Directory runbook', 'OIDC milestone']);
    expect(part('ui-status-chip')).toEqual(['Status: To do', 'Status: In review']);
    expect(rows[0].querySelector('a')?.getAttribute('href')).toBe('/issues/PLAT-176');
    const all = page().querySelector('a.all')!;
    expect(all.textContent?.trim()).toBe('See all in the search (24)');
    const href = new URL(all.getAttribute('href') ?? '', 'http://localhost');
    expect([href.pathname, href.searchParams.get('q')]).toEqual(['/search', QUERY]);
    expect(await axeViolations(page())).toEqual([]);
  });

  it('says when no unresolved ticket is assigned', async () => {
    const { search, page, settle } = await render();
    search.flush({ items: [], nextCursor: null, total: 0 });
    await settle();
    expect(page().querySelector('.empty')?.textContent).toBe('No unresolved ticket is assigned to you.');
    expect(page().querySelector('a.all')).toBeNull();
  });

  it('tells when the tickets cannot be read', async () => {
    const { search, page, settle } = await render();
    search.flush({ code: 'internal', status: 500, title: 'Error' }, { status: 500, statusText: 'Error' });
    await settle();
    expect(page().querySelector('ui-error-state')).not.toBeNull();
  });
});
