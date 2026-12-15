/**
 * Tests of the unread count (L05-US07, L15-US06), the API mocked at the
 * HTTP level: a burst of refreshes reads it once at once, then once more
 * after the interval, never once per call.
 */
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { provideApi } from 'ui';

import { NotificationCenter, UNREAD_MIN_INTERVAL_MS } from './notification-center';

const UNREAD = '/api/v1/me/notifications/unread';

describe('the unread count', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => {
    TestBed.inject(HttpTestingController).verify();
    vi.useRealTimers();
  });

  function setup() {
    TestBed.configureTestingModule({ providers: [provideApi(), provideHttpClientTesting()] });
    return { center: TestBed.inject(NotificationCenter), http: TestBed.inject(HttpTestingController) };
  }

  it('reads a burst of refreshes once at once, then once after the interval', async () => {
    const { center, http } = setup();
    const first = center.refresh();
    expect(center.refresh()).toBe(first);
    await vi.advanceTimersByTimeAsync(0);
    const reads = http.match(UNREAD);
    expect(reads.length).toBe(1);
    reads[0].flush({ total: 2, byTenant: [] });
    await first;
    expect(center.unread()).toBe(2);

    // A hundred signals during the next second: one reading, at its end.
    for (let i = 0; i < 100; i++) void center.refresh();
    await vi.advanceTimersByTimeAsync(UNREAD_MIN_INTERVAL_MS - 10);
    expect(http.match(UNREAD).length).toBe(0);
    await vi.advanceTimersByTimeAsync(10);
    const later = http.match(UNREAD);
    expect(later.length).toBe(1);
    later[0].flush({ total: 102, byTenant: [] });
    await vi.advanceTimersByTimeAsync(0);
    expect(center.unread()).toBe(102);
  });

  it('reads at once when the last reading is older than the interval', async () => {
    const { center, http } = setup();
    void center.refresh();
    await vi.advanceTimersByTimeAsync(0);
    http.expectOne(UNREAD).flush({ total: 1, byTenant: [] });
    await vi.advanceTimersByTimeAsync(UNREAD_MIN_INTERVAL_MS * 5);
    void center.refresh();
    await vi.advanceTimersByTimeAsync(0);
    http.expectOne(UNREAD).flush({ total: 0, byTenant: [] });
    await vi.advanceTimersByTimeAsync(0);
    expect(center.unread()).toBe(0);
  });

  it('keeps the last count when the API cannot answer', async () => {
    const { center, http } = setup();
    center.update(4);
    void center.refresh();
    await vi.advanceTimersByTimeAsync(0);
    http.expectOne(UNREAD).flush({ code: 'unavailable' }, { status: 503, statusText: 'Unavailable' });
    await vi.advanceTimersByTimeAsync(0);
    expect(center.unread()).toBe(4);
  });
});
