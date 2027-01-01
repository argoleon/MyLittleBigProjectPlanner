/**
 * Tests of time logging (L10-US01): which durations the dialog accepts
 * before asking the API (unit); the log time dialog and the Time spent tab
 * of a ticket with the API mocked at the HTTP level and the real
 * translations (integration): logging time with the ticket's time spent
 * once saved, changing an entry with its version, field errors of the API
 * on their field, the entries with their totals, who may log, change and
 * delete, the list read again; accessibility.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { MAT_DIALOG_DATA, MatDialog, MatDialogRef } from '@angular/material/dialog';
import { provideRouter } from '@angular/router';
import { Issue, IssueTimeEntryPage, LocaleService, TimeEntry, provideApi, provideMaterialDefaults, todayIn } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { IssueTime } from '../issues/issue-time';
import {
  TimeEntryDialog,
  TimeEntryDialogData,
  durationError,
  durationErrorKey,
  durationText,
  remainingError,
  remainingErrorKey,
  suggestRemaining,
} from './time-entry-dialog';

const ISSUE = { id: 'i1', key: 'PLAT-142', summary: 'Migrate to OIDC', project: { id: 'p1', key: 'PLAT', name: 'Identity platform' } } as unknown as Issue;

function entry(id: string, rest: Partial<TimeEntry> = {}): TimeEntry {
  return {
    id,
    issue: { id: 'i1', key: 'PLAT-142', summary: 'Migrate to OIDC' },
    author: { id: 'a1', name: 'Camille Martin' },
    workDate: '2026-11-06',
    minutes: 180,
    comment: 'OIDC client set up in staging',
    billable: true,
    origin: 'interface',
    createdAt: '2026-11-06T17:20:00Z',
    updatedAt: '2026-11-06T17:20:00Z',
    version: 1,
    canChange: true,
    ...rest,
  };
}

async function settle(): Promise<void> {
  for (let i = 0; i < 3; i++) {
    await new Promise((resolve) => setTimeout(resolve, 20));
    TestBed.tick();
  }
}

const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim();

/** The request to `url`, once it is sent (dialogs close with an animation). */
async function sent(http: HttpTestingController, url: string): Promise<TestRequest> {
  for (let i = 0; i < 50; i++) {
    const [request] = http.match(url);
    if (request) return request;
    await settle();
  }
  return http.expectOne(url);
}

async function type(host: HTMLElement, selector: string, value: string): Promise<void> {
  const input = host.querySelector(selector) as HTMLInputElement | HTMLTextAreaElement;
  input.value = value;
  input.dispatchEvent(new Event('input'));
  input.dispatchEvent(new Event('blur'));
  await settle();
}

describe('durations the dialog accepts', () => {
  it('takes 1 minute to 24 h, however typed', () => {
    for (const typed of ['1h30', '1.5', '1,5', '90m', '1:30', '24h', '1m']) expect(durationError(typed), typed).toBeNull();
    expect(durationError('')).toBe('required');
    expect(durationError('soon')).toBe('invalid');
    expect(durationError('1h90')).toBe('invalid');
    expect(durationError('0')).toBe('out_of_range');
    expect(durationError('25h')).toBe('out_of_range');
  });

  it('says why in words, the API first', () => {
    expect(durationErrorKey({ api: 'errors.field.day_limit', invalid: true })).toBe('errors.field.day_limit');
    expect(durationErrorKey({ invalid: true })).toBe('time.dialog.durationInvalid');
    expect(durationErrorKey({ out_of_range: true })).toBe('time.dialog.durationRange');
    expect(durationErrorKey({ required: true })).toBe('errors.field.required');
    expect(durationErrorKey(null)).toBe('');
  });
});

describe('remaining work in the dialog (L10-US02)', () => {
  it('suggests the remaining work less the time logged, never below zero, nothing when not estimated', () => {
    expect(suggestRemaining(600, 180)).toBe(420);
    expect(suggestRemaining(120, 180)).toBe(0);
    expect(suggestRemaining(300, 0)).toBe(300);
    expect(suggestRemaining(null, 180)).toBeNull();
  });

  it('shows durations to change in a form every language reads back', () => {
    expect(durationText(420)).toBe('7h');
    expect(durationText(90)).toBe('1h30');
    expect(durationText(65)).toBe('1h05');
    expect(durationText(60_000)).toBe('1000h');
    expect(durationText(0)).toBe('0h');
  });

  it('takes empty, zero or more, and says why not', () => {
    for (const typed of ['', '0', '7h', '1,5', '1000h']) expect(remainingError(typed), typed).toBeNull();
    expect(remainingError('-1')).toBe('invalid');
    expect(remainingError('soon')).toBe('invalid');
    expect(remainingError('20000h')).toBe('out_of_range');
    expect(remainingErrorKey({ invalid: true })).toBe('time.dialog.durationInvalid');
    expect(remainingErrorKey({ out_of_range: true })).toBe('errors.field.out_of_range');
    expect(remainingErrorKey({ api: 'errors.field.not_applicable' })).toBe('errors.field.not_applicable');
  });
});

describe('TimeEntryDialog', () => {
  function open(data: TimeEntryDialogData) {
    const closed: unknown[] = [];
    TestBed.configureTestingModule({
      providers: [
        provideApi(),
        provideHttpClientTesting(),
        provideI18nTesting(),
        provideMaterialDefaults(),
        { provide: MatDialogRef, useValue: { close: (value: unknown) => closed.push(value) } },
        { provide: MAT_DIALOG_DATA, useValue: data },
      ],
    });
    const http = TestBed.inject(HttpTestingController);
    const fixture = TestBed.createComponent(TimeEntryDialog);
    const host = fixture.nativeElement as HTMLElement;
    return { http, host, closed };
  }

  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('logs time today, with the ticket time spent once saved', async () => {
    const { http, host, closed } = open({ issue: ISSUE, spentMinutes: 720, remainingMinutes: null, canEstimate: true });
    await settle();
    expect(text(host.querySelector('.ticket'))).toBe('PLAT-142 · Migrate to OIDC');
    const remaining = host.querySelector('input[formcontrolname="remaining"]') as HTMLInputElement;
    expect(remaining.value).toBe('');
    expect(text(remaining.closest('mat-form-field')?.querySelector('mat-hint'))).toBe('Not estimated yet. The burndown in hours relies on this value.');
    expect(text(host.querySelector('.spent'))).toBe('schedule Time spent on this ticket once saved: 12 h');
    await type(host, 'input[formcontrolname="duration"]', '3h');
    await type(host, 'textarea[formcontrolname="comment"]', ' OIDC client ');
    expect(text(host.querySelector('.spent'))).toContain('15 h');
    expect(await axeViolations(host)).toEqual([]);
    (host.querySelector('mat-slide-toggle button') as HTMLElement).click();
    await settle();
    (host.querySelector('button.save') as HTMLElement).click();
    await settle();
    const saved = http.expectOne('/api/v1/issues/i1/time-entries');
    expect(saved.request.method).toBe('POST');
    const today = todayIn(TestBed.inject(LocaleService).timeZone());
    // Not estimated and left empty: no remaining work sent.
    expect(saved.request.body).toEqual({ workDate: today, duration: '3h', comment: 'OIDC client', billable: true });
    saved.flush(entry('e1'));
    await settle();
    expect(closed).toEqual([entry('e1')]);
  });

  it('suggests the remaining work less the time typed, and sends it, until changed by hand', async () => {
    const { http, host, closed } = open({ issue: ISSUE, spentMinutes: 720, remainingMinutes: 600, canEstimate: true });
    await settle();
    const remaining = () => host.querySelector('input[formcontrolname="remaining"]') as HTMLInputElement;
    expect(remaining().value).toBe('10h');
    expect(text(remaining().closest('mat-form-field')?.querySelector('mat-hint'))).toBe(
      'Before this entry: 10 h. The burndown in hours relies on this value.',
    );
    await type(host, 'input[formcontrolname="duration"]', '3h');
    expect(remaining().value).toBe('7h');
    await type(host, 'input[formcontrolname="duration"]', '12h');
    expect(remaining().value).toBe('0h');
    await type(host, 'input[formcontrolname="duration"]', '3h');
    await type(host, 'input[formcontrolname="remaining"]', '4h');
    await type(host, 'input[formcontrolname="duration"]', '2h');
    expect(remaining().value, 'changed by hand: kept').toBe('4h');
    expect(await axeViolations(host)).toEqual([]);
    (host.querySelector('button.save') as HTMLElement).click();
    await settle();
    const saved = http.expectOne('/api/v1/issues/i1/time-entries');
    expect(saved.request.body.remaining).toBe('4h');
    saved.flush(
      { code: 'validation_failed', status: 400, title: 'Validation failed', errors: [{ field: 'remaining', code: 'not_applicable' }] },
      { status: 400, statusText: 'Bad Request', headers: { 'content-type': 'application/problem+json' } },
    );
    await settle();
    expect(text(remaining().closest('mat-form-field')?.querySelector('mat-error'))).toBeTruthy();
    expect(closed).toEqual([]);
  });

  it('offers no remaining work to those who may not re-estimate, and sends none', async () => {
    const { http, host } = open({ issue: ISSUE, spentMinutes: 0, remainingMinutes: 600, canEstimate: false });
    await settle();
    expect(host.querySelector('input[formcontrolname="remaining"]')).toBeNull();
    await type(host, 'input[formcontrolname="duration"]', '1h');
    (host.querySelector('button.save') as HTMLElement).click();
    await settle();
    const saved = http.expectOne('/api/v1/issues/i1/time-entries');
    expect('remaining' in saved.request.body).toBe(false);
    saved.flush(entry('e1'));
    await settle();
  });

  it('refuses a duration it cannot read before asking the API', async () => {
    const { host, closed } = open({ issue: ISSUE, spentMinutes: 0, remainingMinutes: null, canEstimate: false });
    await settle();
    await type(host, 'input[formcontrolname="duration"]', 'soon');
    (host.querySelector('button.save') as HTMLElement).click();
    await settle();
    expect(text(host.querySelector('mat-error'))).toBe('Type a duration such as 1h30, 1.5 or 90m.');
    await type(host, 'input[formcontrolname="duration"]', '25h');
    expect(text(host.querySelector('mat-error'))).toBe('Between 1 minute and 24 h.');
    expect(closed).toEqual([]);
  });

  it('changes an entry with its version, and puts the API field errors on their field', async () => {
    const shown = entry('e1', { minutes: 90, billable: false, version: 3 });
    const { http, host, closed } = open({ issue: ISSUE, entry: shown, spentMinutes: 600, remainingMinutes: 600, canEstimate: true });
    await settle();
    expect(text(host.querySelector('h2'))).toBe('Change the time logged');
    expect((host.querySelector('input[formcontrolname="duration"]') as HTMLInputElement).value).toBe('1h30');
    // Changing an entry shows the remaining work as it is, sent only once changed.
    expect((host.querySelector('input[formcontrolname="remaining"]') as HTMLInputElement).value).toBe('10h');
    expect(text(host.querySelector('.spent'))).toContain('10 h');
    await type(host, 'input[formcontrolname="duration"]', '2h');
    expect(text(host.querySelector('.spent'))).toContain('10 h 30 min');
    (host.querySelector('button.save') as HTMLElement).click();
    await settle();
    let request: TestRequest = http.expectOne('/api/v1/time-entries/e1');
    expect(request.request.method).toBe('PUT');
    expect(request.request.headers.get('If-Match')).toBe('"3"');
    expect(request.request.body).toEqual({ workDate: '2026-11-06', duration: '2h', comment: 'OIDC client set up in staging', billable: false });
    request.flush(
      { code: 'validation_failed', status: 400, title: 'Validation failed', errors: [{ field: 'duration', code: 'day_limit' }, { field: 'workDate', code: 'in_future' }] },
      { status: 400, statusText: 'Bad Request', headers: { 'content-type': 'application/problem+json' } },
    );
    await settle();
    const errors = Array.from(host.querySelectorAll('mat-error')).map((e) => text(e));
    expect(errors).toEqual(['Time is logged up to today, not ahead.', 'Your time on this day would exceed 24 h.']);
    expect(closed).toEqual([]);

    // Someone changed it meanwhile.
    await type(host, 'input[formcontrolname="duration"]', '1h');
    (host.querySelector('button.save') as HTMLElement).click();
    await settle();
    request = http.expectOne('/api/v1/time-entries/e1');
    request.flush(
      { code: 'precondition_failed', status: 412, title: 'Precondition failed' },
      { status: 412, statusText: 'Precondition Failed', headers: { 'content-type': 'application/problem+json' } },
    );
    await settle();
    expect(text(host.querySelector('[role="alert"]'))).toBe('This entry changed since you opened it: cancel and change it again.');
  });
});

describe('IssueTime', () => {
  const PAGE: IssueTimeEntryPage = {
    items: [entry('e2', { workDate: '2026-11-09', minutes: 90, billable: false, comment: null, origin: 'mcp' }), entry('e1', { canChange: false })],
    nextCursor: null,
    totalMinutes: 270,
    billableMinutes: 180,
    canLog: true,
    remainingMinutes: 3840,
    canEstimate: true,
  };

  async function open(page: IssueTimeEntryPage | null = PAGE) {
    TestBed.configureTestingModule({
      providers: [provideRouter([]), provideApi(), provideHttpClientTesting(), provideI18nTesting(), provideMaterialDefaults()],
    });
    const http = TestBed.inject(HttpTestingController);
    const fixture = TestBed.createComponent(IssueTime);
    fixture.componentRef.setInput('issue', ISSUE);
    const totals: number[] = [];
    const canLog: boolean[] = [];
    const estimates: unknown[] = [];
    fixture.componentInstance.totalChange.subscribe((t) => totals.push(t));
    fixture.componentInstance.canLogChange.subscribe((c) => canLog.push(c));
    fixture.componentInstance.estimateChange.subscribe((e) => estimates.push(e));
    await settle();
    const listed = http.expectOne('/api/v1/issues/i1/time-entries?limit=50');
    if (page) listed.flush(page);
    else listed.flush({ code: 'internal', status: 500, title: 'Internal' }, { status: 500, statusText: 'Error', headers: { 'content-type': 'application/problem+json' } });
    await settle();
    return { http, fixture, host: fixture.nativeElement as HTMLElement, totals, canLog, estimates };
  }

  afterEach(async () => {
    TestBed.inject(MatDialog).closeAll();
    await new Promise((resolve) => setTimeout(resolve, 50));
    TestBed.inject(HttpTestingController).verify({ ignoreCancelled: true });
  });

  it('lists the entries with the time spent, its billable part and where they came from', async () => {
    const { host, totals, canLog, estimates } = await open();
    expect(text(host.querySelector('.total'))).toBe('Time spent: 4 h 30 min');
    expect(text(host.querySelector('.billable-total'))).toBe('of which billable: 3 h');
    const rows = Array.from(host.querySelectorAll('li.entry')).map((li) => Array.from(li.querySelectorAll('.meta > span:not(.actions)')).map((span) => text(span)));
    expect(rows).toEqual([
      ['Camille Martin', 'Monday, November 9, 2026', '1 h 30 min', 'via MCP'],
      ['Camille Martin', 'Friday, November 6, 2026', '3 h', 'Billable'],
    ]);
    expect(host.querySelectorAll('li.entry')[1].querySelector('.actions')).toBeNull();
    expect(host.querySelectorAll('li.entry')[0].querySelector('.comment')).toBeNull();
    expect(text(host.querySelectorAll('li.entry')[1].querySelector('.comment'))).toBe('OIDC client set up in staging');
    expect(host.querySelector('li.entry button.edit')?.getAttribute('aria-label')).toBe('Change the time Camille Martin logged on Nov 9, 2026');
    expect(host.querySelector('button.log')).not.toBeNull();
    expect(totals).toEqual([270]);
    expect(canLog).toEqual([true]);
    expect(estimates).toEqual([{ remainingMinutes: 3840, canEstimate: true }]);
    expect(await axeViolations(host)).toEqual([]);
  });

  it('offers no logging to those who may not, and says when nothing is logged', async () => {
    const { host, canLog } = await open({
      items: [],
      nextCursor: null,
      totalMinutes: 0,
      billableMinutes: 0,
      canLog: false,
      remainingMinutes: null,
      canEstimate: false,
    });
    expect(host.querySelector('button.log')).toBeNull();
    expect(text(host.querySelector('.empty'))).toBe('No time logged yet.');
    expect(canLog).toEqual([false]);
  });

  it('names who logged imported time, without an account here (P01-US02)', async () => {
    const { host } = await open({
      ...PAGE,
      items: [entry('e1', { author: null, externalAuthor: 'Eve Gone', origin: 'import', canChange: true }), entry('e2', { author: null, canChange: false })],
    });
    expect(Array.from(host.querySelectorAll('li.entry .author')).map(text)).toEqual(['Eve Gone (no account)', 'Former member']);
    expect(host.querySelector('li.entry button.remove')?.getAttribute('aria-label')).toContain('Eve Gone (no account)');
  });

  it('reads more entries on demand', async () => {
    const { http, host } = await open({ ...PAGE, nextCursor: 'c2' });
    (host.querySelector('button.more') as HTMLElement).click();
    await settle();
    http.expectOne('/api/v1/issues/i1/time-entries?limit=50&cursor=c2').flush({ ...PAGE, items: [entry('e0', { workDate: '2026-11-02' })], nextCursor: null });
    await settle();
    expect(host.querySelectorAll('li.entry').length).toBe(3);
    expect(host.querySelector('button.more')).toBeNull();
  });

  it('deletes an entry once confirmed, and reads the list again', async () => {
    const { http, host, totals } = await open();
    (host.querySelector('li.entry button.remove') as HTMLElement).click();
    await settle();
    const confirm = Array.from(document.querySelectorAll('mat-dialog-container button')).find((b) => text(b) === 'Delete') as HTMLElement;
    confirm.click();
    await settle();
    const deleted = await sent(http, '/api/v1/time-entries/e2');
    expect(deleted.request.method).toBe('DELETE');
    expect(deleted.request.headers.get('If-Match')).toBe('"1"');
    deleted.flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    (await sent(http, '/api/v1/issues/i1/time-entries?limit=50')).flush({ ...PAGE, items: [PAGE.items[1]], totalMinutes: 180 });
    await settle();
    expect(host.querySelectorAll('li.entry').length).toBe(1);
    expect(totals).toEqual([270, 180]);
  });

  it('shows a failure with a retry', async () => {
    const { host } = await open(null);
    expect(host.querySelector('ui-error-state')).not.toBeNull();
  });
});
