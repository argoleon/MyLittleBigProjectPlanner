/**
 * Tests of "My time" (L10-US03): the week shown and its navigation, the
 * rows grouped by day (unit); the page with the API mocked at the HTTP
 * level and the real translations: a week's entries by day with daily and
 * weekly totals and the billable part, moving from week to week in the
 * member's time zone, changing and deleting entries; accessibility.
 */
import { Location } from '@angular/common';
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { MatDialog } from '@angular/material/dialog';
import { provideRouter } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { IssueTimeEntryPage, LocaleService, TimeEntry, TimeEntryPage, addDays, mondayOf, provideApi, provideMaterialDefaults, todayIn } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { rowsOf, shiftWeek, weekOf } from './my-time';
import { MyTimePage } from './my-time-page';

function entry(id: string, rest: Partial<TimeEntry> = {}): TimeEntry {
  return {
    id,
    issue: { id: 'i1', key: 'PLAT-142', summary: 'Migrate to OIDC' },
    author: { id: 'a1', name: 'Camille Martin' },
    workDate: '2026-11-02',
    minutes: 60,
    comment: null,
    billable: false,
    origin: 'interface',
    createdAt: '2026-11-02T17:20:00Z',
    updatedAt: '2026-11-02T17:20:00Z',
    version: 1,
    canChange: true,
    ...rest,
  };
}

describe('the week of "My time"', () => {
  it('is the one of today, Monday to Sunday, unless another is asked', () => {
    expect(weekOf('2026-12-02')).toEqual({ from: '2026-11-30', to: '2026-12-06' });
    expect(weekOf('2026-12-02', '2026-11-04')).toEqual({ from: '2026-11-02', to: '2026-11-08' });
    expect(weekOf('2026-12-06', '2026-11-30')).toEqual({ from: '2026-11-30', to: '2026-12-06' });
  });

  it('never runs past the current week, nor reads what is not a date', () => {
    expect(weekOf('2026-12-02', '2026-12-09')).toEqual({ from: '2026-11-30', to: '2026-12-06' });
    for (const asked of ['soon', '2026-02-30', '', null, undefined]) {
      expect(weekOf('2026-12-02', asked), String(asked)).toEqual({ from: '2026-11-30', to: '2026-12-06' });
    }
  });

  it('moves a week at a time, across months and years', () => {
    expect(shiftWeek({ from: '2026-12-28', to: '2027-01-03' }, 1)).toEqual({ from: '2027-01-04', to: '2027-01-10' });
    expect(shiftWeek({ from: '2026-11-02', to: '2026-11-08' }, -1)).toEqual({ from: '2026-10-26', to: '2026-11-01' });
  });
});

describe('the rows of "My time"', () => {
  it('put each day before its entries, with the totals the API gives', () => {
    const entries = [
      entry('e1'),
      entry('e2', { workDate: '2026-11-06', minutes: 180, billable: true }),
      entry('e3', { workDate: '2026-11-06', minutes: 120 }),
    ];
    const days = [
      { date: '2026-11-02', minutes: 60, billableMinutes: 0 },
      // More entries that day than read yet.
      { date: '2026-11-06', minutes: 420, billableMinutes: 300 },
    ];
    expect(rowsOf(entries, days)).toEqual([
      { kind: 'day', date: '2026-11-02', minutes: 60, billableMinutes: 0 },
      { kind: 'entry', entry: entries[0] },
      { kind: 'day', date: '2026-11-06', minutes: 420, billableMinutes: 300 },
      { kind: 'entry', entry: entries[1] },
      { kind: 'entry', entry: entries[2] },
    ]);
  });

  it('add up the entries of a day the API gives no total for, and are none without entries', () => {
    const entries = [entry('e2', { workDate: '2026-11-06', minutes: 180, billable: true }), entry('e3', { workDate: '2026-11-06', minutes: 120 })];
    expect(rowsOf(entries, [])[0]).toEqual({ kind: 'day', date: '2026-11-06', minutes: 300, billableMinutes: 180 });
    expect(rowsOf([], [])).toEqual([]);
  });
});

describe('MyTimePage', () => {
  const WEEK: TimeEntryPage = {
    items: [
      entry('e1', { comment: 'Kick-off' }),
      entry('e2', { workDate: '2026-11-06', minutes: 180, billable: true, comment: 'OIDC client', origin: 'mcp' }),
      entry('e3', { workDate: '2026-11-06', minutes: 120, issue: { id: 'i2', key: 'CRM-7', summary: 'Customer forms' }, canChange: false }),
    ],
    nextCursor: null,
    days: [
      { date: '2026-11-02', minutes: 60, billableMinutes: 0 },
      { date: '2026-11-06', minutes: 300, billableMinutes: 180 },
    ],
    weeks: [{ start: '2026-11-02', minutes: 360, billableMinutes: 180 }],
    totalMinutes: 360,
    billableMinutes: 180,
  };
  const EMPTY: TimeEntryPage = { items: [], nextCursor: null, days: [], weeks: [], totalMinutes: 0, billableMinutes: 0 };

  async function settle(): Promise<void> {
    for (let i = 0; i < 3; i++) {
      await new Promise((resolve) => setTimeout(resolve, 20));
      TestBed.tick();
    }
  }

  const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim();
  /** What a cell reads, its parts apart, icons left out. */
  const cell = (td: Element) =>
    Array.from(td.childNodes)
      .filter((node) => node.nodeType !== Node.COMMENT_NODE && node.nodeName !== 'MAT-ICON' && node.nodeName !== 'BUTTON')
      .map((node) => node.textContent?.replace(/\s+/g, ' ').trim())
      .filter(Boolean)
      .join(' ');

  async function open(url: string) {
    TestBed.configureTestingModule({
      providers: [provideRouter([{ path: 'time', component: MyTimePage }]), provideApi(), provideHttpClientTesting(), provideI18nTesting(), provideMaterialDefaults()],
    });
    const http = TestBed.inject(HttpTestingController);
    /** The request to `url`, once it is sent. */
    const sent = async (expected: string): Promise<TestRequest> => {
      for (let i = 0; i < 50; i++) {
        const [request] = http.match(expected);
        if (request) return request;
        await settle();
      }
      return http.expectOne(expected);
    };
    const harness = await RouterTestingHarness.create();
    await harness.navigateByUrl(url);
    await settle();
    const host = () => harness.routeNativeElement as HTMLElement;
    return { http, sent, host };
  }

  const listed = (from: string) => `/api/v1/me/time-entries?from=${from}&to=${addDays(from, 6)}&limit=200`;

  afterEach(async () => {
    TestBed.inject(MatDialog).closeAll();
    await new Promise((resolve) => setTimeout(resolve, 50));
    TestBed.inject(HttpTestingController).verify({ ignoreCancelled: true });
  });

  it('shows a week by day with daily and weekly totals, billable time apart', async () => {
    const { sent, host } = await open('/time?week=2026-11-04');
    (await sent(listed('2026-11-02'))).flush(WEEK);
    await settle();
    expect(text(host().querySelector('h1'))).toBe('My time');
    expect(text(host().querySelector('h2.week'))).toBe('Week 45: Nov 2 – Nov 8, 2026');
    expect(text(host().querySelector('.totals .total'))).toBe('Week total: 6 h');
    expect(text(host().querySelector('.totals .billable-total'))).toBe('Billable: 3 h');
    const rows = Array.from(host().querySelectorAll('tbody tr')).map((tr) =>
      tr.classList.contains('day-row')
        ? ['day', ...Array.from(tr.querySelectorAll('th > span')).map((span) => text(span))]
        : Array.from(tr.querySelectorAll('td')).map(cell),
    );
    expect(rows).toEqual([
      ['day', 'Monday, November 2, 2026', '1 h'],
      ['PLAT-142 Migrate to OIDC', 'Kick-off', '1 h', '', ''],
      ['day', 'Friday, November 6, 2026', '5 h', 'of which billable: 3 h'],
      ['PLAT-142 Migrate to OIDC', 'OIDC client via MCP', '3 h', 'Billable', ''],
      ['CRM-7 Customer forms', '', '2 h', '', ''],
    ]);
    expect(host().querySelector('tbody a')?.getAttribute('href')).toBe('/issues/PLAT-142');
    // Their own entries they may no longer change offer nothing.
    const actions = Array.from(host().querySelectorAll('tbody tr.entry-row')).map((tr) => tr.querySelectorAll('td.actions button').length);
    expect(actions).toEqual([2, 2, 0]);
    expect(host().querySelector('button.edit')?.getAttribute('aria-label')).toBe('Change the time logged on PLAT-142 on Nov 2, 2026');
    expect(await axeViolations(host())).toEqual([]);
  });

  it('moves from week to week in the member’s time zone, up to the current one', async () => {
    const { sent, host } = await open('/time?week=2026-11-04');
    (await sent(listed('2026-11-02'))).flush(WEEK);
    await settle();
    (host().querySelector('button.previous') as HTMLElement).click();
    await settle();
    (await sent(listed('2026-10-26'))).flush(EMPTY);
    await settle();
    expect(TestBed.inject(Location).path()).toBe('/time?week=2026-10-26');
    expect(text(host().querySelector('h2.week'))).toBe('Week 44: Oct 26 – Nov 1, 2026');
    expect(text(host().querySelector('ui-empty-state'))).toContain('No time logged this week');
    expect(text(host().querySelector('.totals .total'))).toBe('Week total: 0 h');

    // This week: in the member's time zone, with nothing after it.
    const today = todayIn(TestBed.inject(LocaleService).timeZone());
    (host().querySelector('button.current') as HTMLElement).click();
    await settle();
    (await sent(listed(mondayOf(today)))).flush(EMPTY);
    await settle();
    expect(TestBed.inject(Location).path()).toBe('/time');
    expect((host().querySelector('button.next') as HTMLButtonElement).disabled).toBe(true);
    expect((host().querySelector('button.current') as HTMLButtonElement).disabled).toBe(true);
  });

  it('changes an entry in the time dialog, then reads the week again', async () => {
    const { sent, host } = await open('/time?week=2026-11-04');
    (await sent(listed('2026-11-02'))).flush(WEEK);
    await settle();
    (host().querySelector('button.edit') as HTMLElement).click();
    await settle();
    const ticket: IssueTimeEntryPage = {
      items: [],
      nextCursor: 'c',
      totalMinutes: 600,
      billableMinutes: 0,
      canLog: true,
      remainingMinutes: 120,
      canEstimate: true,
    };
    (await sent('/api/v1/issues/i1/time-entries?limit=1')).flush(ticket);
    await settle();
    const dialog = document.querySelector('mat-dialog-container') as HTMLElement;
    expect(text(dialog.querySelector('.ticket'))).toBe('PLAT-142 · Migrate to OIDC');
    expect(text(dialog.querySelector('.spent'))).toContain('10 h');
    const duration = dialog.querySelector('input[formcontrolname="duration"]') as HTMLInputElement;
    duration.value = '2h';
    duration.dispatchEvent(new Event('input'));
    await settle();
    expect(text(dialog.querySelector('.spent'))).toContain('11 h');
    (dialog.querySelector('button.save') as HTMLElement).click();
    await settle();
    const saved = await sent('/api/v1/time-entries/e1');
    expect(saved.request.method).toBe('PUT');
    expect(saved.request.body).toEqual({ workDate: '2026-11-02', duration: '2h', comment: 'Kick-off', billable: false });
    saved.flush(entry('e1', { minutes: 120, comment: 'Kick-off', version: 2 }));
    await settle();
    (await sent(listed('2026-11-02'))).flush({
      ...WEEK,
      items: [entry('e1', { minutes: 120, comment: 'Kick-off' }), ...WEEK.items.slice(1)],
      days: [{ date: '2026-11-02', minutes: 120, billableMinutes: 0 }, WEEK.days[1]],
      totalMinutes: 420,
    });
    await settle();
    expect(text(host().querySelector('.totals .total'))).toBe('Week total: 7 h');
    expect(text(host().querySelector('tbody tr.day-row th > span'))).toBe('Monday, November 2, 2026');
  });

  it('deletes an entry once confirmed, and reads the week again', async () => {
    const { sent, host } = await open('/time?week=2026-11-04');
    (await sent(listed('2026-11-02'))).flush(WEEK);
    await settle();
    (host().querySelector('button.remove') as HTMLElement).click();
    await settle();
    const confirm = Array.from(document.querySelectorAll('mat-dialog-container button')).find((b) => text(b) === 'Delete') as HTMLElement;
    confirm.click();
    await settle();
    const deleted = await sent('/api/v1/time-entries/e1');
    expect(deleted.request.method).toBe('DELETE');
    expect(deleted.request.headers.get('If-Match')).toBe('"1"');
    deleted.flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    (await sent(listed('2026-11-02'))).flush({ ...WEEK, items: WEEK.items.slice(1), days: [WEEK.days[1]], totalMinutes: 300 });
    await settle();
    expect(host().querySelectorAll('tbody tr.day-row').length).toBe(1);
    expect(text(host().querySelector('.totals .total'))).toBe('Week total: 5 h');
  });

  it('reads more entries on demand, and shows a failure with a retry', async () => {
    const { sent, host, http } = await open('/time?week=2026-11-04');
    (await sent(listed('2026-11-02'))).flush({ ...WEEK, items: WEEK.items.slice(0, 2), nextCursor: 'c2' });
    await settle();
    (host().querySelector('button.more') as HTMLElement).click();
    await settle();
    (await sent(`${listed('2026-11-02')}&cursor=c2`)).flush({ ...WEEK, items: WEEK.items.slice(2) });
    await settle();
    expect(host().querySelectorAll('tbody tr.entry-row').length).toBe(3);
    expect(host().querySelector('button.more')).toBeNull();

    (host().querySelector('button.previous') as HTMLElement).click();
    await settle();
    http
      .expectOne(listed('2026-10-26'))
      .flush({ code: 'internal', status: 500, title: 'Internal' }, { status: 500, statusText: 'Error', headers: { 'content-type': 'application/problem+json' } });
    await settle();
    expect(host().querySelector('ui-error-state')).not.toBeNull();
  });
});
