/**
 * Tests of the page of a bulk action (L06-US08), where its notification
 * leads: its report once done, read again while it runs (L15-US05: its
 * progress bar, read again on its real-time signals, every few seconds
 * while the stream is cut, now and then anyway), gone once expired, and
 * accessibility.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { provideRouter, withComponentInputBinding } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { BulkAction, EVENT_SOURCE, EventSourceLike, Realtime, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { BULK_FALLBACK_MS, BULK_POLL_MS, BulkActionPage } from './bulk-action-page';

/** A real-time stream the test drives. */
class FakeSource implements EventSourceLike {
  readyState = 0;
  onerror: ((event: Event) => unknown) | null = null;
  onopen: ((event: Event) => unknown) | null = null;
  private readonly listeners = new Map<string, ((event: MessageEvent) => void)[]>();

  addEventListener(type: string, listener: (event: MessageEvent) => void): void {
    this.listeners.set(type, [...(this.listeners.get(type) ?? []), listener]);
  }

  close(): void {
    this.readyState = 2;
  }

  opened(): void {
    this.readyState = 1;
    this.onopen?.(new Event('open'));
  }

  emit(type: string, data: object = {}): void {
    for (const listener of this.listeners.get(type) ?? []) listener(new MessageEvent(type, { data: JSON.stringify(data) }));
  }
}

function bulk(status: BulkAction['status']): BulkAction {
  const done = status === 'done';
  return {
    id: 'b1',
    kind: 'transition',
    status,
    background: true,
    total: 2,
    counts: {
      changed: done ? 1 : 0,
      unchanged: 0,
      refused: done ? 1 : 0,
      withParent: 0,
      waiting: done ? 0 : 2,
      processed: done ? 2 : 0,
      succeeded: done ? 1 : 0,
      failed: done ? 1 : 0,
    },
    items: [
      { issueId: 'i1', key: 'PLAT-1', outcome: done ? 'changed' : null, errors: [] },
      { issueId: 'i2', key: 'PLAT-2', outcome: done ? 'refused' : null, reason: done ? 'permission.denied' : null, errors: [] },
    ],
    createdAt: '2026-11-19T09:00:00Z',
    completedAt: done ? '2026-11-19T09:01:00Z' : null,
    expiresAt: '2026-11-26T09:00:00Z',
  };
}

describe('the page of a bulk action', () => {
  async function open(first: object, status = 200, source?: FakeSource) {
    TestBed.configureTestingModule({
      providers: [
        provideRouter([{ path: 'bulk-actions/:id', component: BulkActionPage }], withComponentInputBinding()),
        provideApi(),
        provideHttpClientTesting(),
        provideI18nTesting(),
        provideMaterialDefaults(),
        ...(source ? [{ provide: EVENT_SOURCE, useValue: () => source }] : []),
      ],
    });
    if (source) {
      TestBed.inject(Realtime).start();
      source.opened();
    }
    const http = TestBed.inject(HttpTestingController);
    const settle = async () => {
      for (let i = 0; i < 3; i++) {
        await new Promise((resolve) => setTimeout(resolve, 20));
        TestBed.tick();
      }
    };
    const reply = async (body: object, code = 200): Promise<TestRequest> => {
      let request: TestRequest | undefined;
      for (let i = 0; i < 50 && !request; i++) {
        [request] = http.match((r) => r.url === '/api/v1/bulk-actions/b1');
        if (!request) await new Promise((resolve) => setTimeout(resolve, 20));
      }
      if (!request) throw new Error('no bulk action read');
      request.flush(body, { status: code, statusText: 'S', headers: code >= 400 ? { 'content-type': 'application/problem+json' } : {} });
      await settle();
      return request;
    };
    const harness = await RouterTestingHarness.create();
    await harness.navigateByUrl('/bulk-actions/b1');
    await reply(first, status);
    const page = () => harness.routeNativeElement as HTMLElement;
    const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim();
    const reads = () => http.match((r) => r.url === '/api/v1/bulk-actions/b1');
    return { page, text, reply, http, reads };
  }

  it('shows the report of a bulk action done', async () => {
    const { page, text } = await open(bulk('done'));
    expect(text(page().querySelector('h1'))).toBe('Bulk status change');
    expect(text(page().querySelector('.counts'))).toBe('1 changed, 0 already so, 1 left unchanged');
    expect(page().querySelectorAll('tbody tr').length).toBe(2);
    expect(await axeViolations(page())).toEqual([]);
  });

  it('reads a running bulk action again every few seconds while no signal can come', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const { page, text, reply } = await open(bulk('running'));
      expect(text(page().querySelector('.note'))).toBe('0 of 2 tickets processed · Still running: this page follows it as it moves on.');
      const bar = page().querySelector('mat-progress-bar');
      expect(bar?.getAttribute('aria-valuenow')).toBe('0');
      expect(bar?.getAttribute('aria-label')).toBe('0 of 2 tickets processed');
      expect(await axeViolations(page())).toEqual([]);
      expect(text(page().querySelector('.counts'))).toBe('0 changed, 0 already so, 0 left unchanged · 2 waiting');
      await vi.advanceTimersByTimeAsync(BULK_POLL_MS);
      await reply(bulk('done'));
      expect(page().querySelector('.note')).toBeNull();
      expect(page().querySelector('mat-progress-bar')).toBeNull();
      expect(text(page().querySelector('.counts'))).toBe('1 changed, 0 already so, 1 left unchanged');
    } finally {
      vi.useRealTimers();
    }
  });

  it('follows a running bulk action through its signals, and reads it now and then anyway', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const source = new FakeSource();
      const halfway = { ...bulk('running'), counts: { ...bulk('running').counts, waiting: 1, processed: 1, succeeded: 1, changed: 1 } };
      const { page, reply, reads } = await open(bulk('running'), 200, source);
      // The stream is open: no need to read it every few seconds…
      await vi.advanceTimersByTimeAsync(BULK_POLL_MS * 2);
      expect(reads()).toEqual([]);
      // …another action's signal is not this one's…
      source.emit('bulk', { topic: 'bulk', kind: 'bulk.progressed', bulkId: 'b9' });
      await new Promise((resolve) => setTimeout(resolve, 20));
      expect(reads()).toEqual([]);
      // …its own is read at once.
      source.emit('bulk', { topic: 'bulk', kind: 'bulk.progressed', bulkId: 'b1' });
      await reply(halfway);
      expect(page().querySelector('mat-progress-bar')?.getAttribute('aria-valuenow')).toBe('50');
      // A signal missed: read again all the same, a little later (at the
      // first look after the fallback delay).
      await vi.advanceTimersByTimeAsync(BULK_FALLBACK_MS + BULK_POLL_MS);
      await reply(bulk('done'));
      expect(page().querySelector('mat-progress-bar')).toBeNull();
      // Done: signals change nothing more.
      source.emit('bulk', { topic: 'bulk', kind: 'bulk.completed', bulkId: 'b1' });
      await vi.advanceTimersByTimeAsync(BULK_FALLBACK_MS);
      expect(reads()).toEqual([]);
    } finally {
      vi.useRealTimers();
    }
  });

  it('says when it is gone', async () => {
    const { page, text } = await open({ code: 'not_found', status: 404, title: 'Not found' }, 404);
    expect(text(page().querySelector('[role="status"]'))).toBe('This report has expired (reports are kept 7 days) or is not yours.');
  });
});
