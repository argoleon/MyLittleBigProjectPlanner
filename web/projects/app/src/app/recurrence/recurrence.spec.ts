/**
 * Tests of recurring tasks (L11-US01): the form to the request for each
 * frequency, the sentence telling a series (unit); the "New recurring
 * task" dialog and the project's card with the API mocked at the HTTP
 * level and the real translations: the types offered, the preview with its
 * rule following the form, an occurrence removed, the series created, the
 * API's refusals on their fields; the page of a series with its upcoming
 * and past occurrence tickets, and a resource's series (L11-US02); a
 * series changed or deleted with a scope, from its page or a ticket's
 * badge (L11-US04); a fixed time, its slots checked and a refused save
 * listed (L11-US06); accessibility.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { MAT_DIALOG_DATA, MatDialog, MatDialogRef } from '@angular/material/dialog';
import { of } from 'rxjs';
import { provideRouter, withComponentInputBinding } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { IssueForm, LocaleService, RecurringSeries, RecurringSeriesList, provideApi, provideMaterialDefaults, todayIn } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { OccurrenceBadge } from './occurrence-badge';
import { ResourceSeries } from './resource-series';
import { SeriesCard } from './series-card';
import { SeriesDialog, SeriesDialogData } from './series-dialog';
import { SeriesPage } from './series-page';
import {
  SeriesFormValue,
  bodyOf,
  fixedTimeOf,
  formValueOf,
  monthWeekOf,
  recurrenceOf,
  slotDaysOf,
  slotMinutes,
  slotValid,
  summaryOf,
  weekdayDate,
  weekdayOf,
} from './series-model';
import { ScopeDialogData, SeriesScopeDialog } from './series-scope-dialog';

const FORM: SeriesFormValue = {
  summary: '  Weekly on-call duty ',
  typeId: 't-task',
  duration: ' 3h ',
  frequency: 'weekly',
  interval: 1,
  startsOn: '2026-11-09',
  weekdays: ['th', 'mo'],
  monthlyMode: 'day',
  end: 'never',
  endsOn: null,
  count: 10,
  nonWorkingDay: 'next',
  missed: 'stay_open',
  fixedTime: false,
  slots: {},
  resourceIds: ['r1'],
  exceptions: ['2026-11-19'],
};

function series(rest: Partial<RecurringSeries> = {}): RecurringSeries {
  return {
    id: 's1',
    projectId: 'p1',
    project: { id: 'p1', key: 'RUN', name: 'Operations' },
    summary: 'Weekly on-call duty',
    typeId: 't-task',
    priority: 'medium',
    durationMinutes: 180,
    frequency: 'weekly',
    interval: 1,
    weekdays: ['mo', 'th'],
    monthDay: null,
    monthWeek: null,
    monthWeekday: null,
    startsOn: '2026-11-09',
    endsOn: null,
    count: null,
    exceptions: [],
    nonWorkingDay: 'next',
    missed: 'stay_open',
    timeZone: 'Europe/Paris',
    rule: 'FREQ=WEEKLY;BYDAY=MO,TH',
    resources: [{ id: 'r1', name: 'Camille Martin', active: true }],
    nextOccurrences: [],
    createdAt: '2026-11-02T09:00:00Z',
    version: 1,
    canChange: false,
    fixedTime: null,
    ...rest,
  };
}

describe('the recurrence of the form', () => {
  it('is weekly on the days chosen, in week order', () => {
    expect(recurrenceOf(FORM)).toEqual({
      frequency: 'weekly',
      interval: 1,
      startsOn: '2026-11-09',
      weekdays: ['mo', 'th'],
      nonWorkingDay: 'next',
      resourceIds: ['r1'],
      exceptions: ['2026-11-19'],
    });
  });

  it('is daily or yearly with its interval, and ends on a date or after N', () => {
    expect(recurrenceOf({ ...FORM, frequency: 'daily', interval: 3, end: 'after', count: 4 })).toEqual({
      frequency: 'daily',
      interval: 3,
      startsOn: '2026-11-09',
      nonWorkingDay: 'next',
      resourceIds: ['r1'],
      exceptions: ['2026-11-19'],
      count: 4,
    });
    const yearly = recurrenceOf({ ...FORM, frequency: 'yearly', end: 'on', endsOn: '2030-11-09' });
    expect(yearly?.endsOn).toBe('2030-11-09');
    expect(yearly?.weekdays).toBeUndefined();
    // An end chosen but not filled: none sent.
    expect(recurrenceOf({ ...FORM, end: 'on', endsOn: null })?.endsOn).toBeUndefined();
  });

  it('is monthly on the start’s day, or on its weekday in the same week of the month', () => {
    expect(recurrenceOf({ ...FORM, frequency: 'monthly' })).toMatchObject({ frequency: 'monthly', monthDay: 9 });
    expect(recurrenceOf({ ...FORM, frequency: 'monthly', monthlyMode: 'weekday', startsOn: '2026-11-10' })).toMatchObject({
      monthWeek: 2,
      monthWeekday: 'tu',
    });
    // From the 29th: the last one.
    expect(recurrenceOf({ ...FORM, frequency: 'monthly', monthlyMode: 'weekday', startsOn: '2026-10-29' })).toMatchObject({
      monthWeek: -1,
      monthWeekday: 'th',
    });
  });

  it('needs a start, and the series its trimmed title and duration', () => {
    expect(recurrenceOf({ ...FORM, startsOn: null })).toBeNull();
    expect(bodyOf({ ...FORM, startsOn: 'soon' })).toBeNull();
    expect(bodyOf(FORM)).toMatchObject({ summary: 'Weekly on-call duty', typeId: 't-task', duration: '3h' });
    expect(bodyOf({ ...FORM, typeId: '' })?.typeId).toBeNull();
  });

  it('fills the form with a series to change it (L11-US04)', () => {
    const value = formValueOf(series({ durationMinutes: 90, count: 12, exceptions: ['2026-11-19'] }));
    expect(value).toMatchObject({
      summary: 'Weekly on-call duty',
      typeId: 't-task',
      duration: '1h30',
      frequency: 'weekly',
      weekdays: ['mo', 'th'],
      monthlyMode: 'day',
      end: 'after',
      count: 12,
      resourceIds: ['r1'],
      exceptions: ['2026-11-19'],
    });
    expect(formValueOf(series({ endsOn: '2027-06-30' })).end).toBe('on');
    expect(formValueOf(series()).end).toBe('never');
    // Weekly without days: the start's; monthly on a weekday.
    expect(formValueOf(series({ weekdays: [] })).weekdays).toEqual(['mo']);
    expect(formValueOf(series({ frequency: 'monthly', monthWeek: 2, monthWeekday: 'tu' })).monthlyMode).toBe('weekday');
    // The form gives the series back.
    expect(bodyOf(value)).toMatchObject({ duration: '1h30', count: 12, weekdays: ['mo', 'th'], startsOn: '2026-11-09' });
  });

  it('gives a fixed time one slot per day of a weekly series, one for every occurrence otherwise (L11-US06)', () => {
    const fixed: SeriesFormValue = {
      ...FORM,
      fixedTime: true,
      slots: { mo: { start: '09:00', end: '12:00' }, th: { start: '14:00', end: '18:00' }, fr: { start: '08:00', end: '09:00' } },
    };
    expect(slotDaysOf('weekly', ['th', 'mo'])).toEqual(['mo', 'th']);
    expect(slotDaysOf('monthly', ['mo'])).toEqual(['all']);
    // Only the days the series repeats on; the duration left out.
    expect(fixedTimeOf(fixed)).toEqual([
      { weekday: 'mo', start: '09:00', end: '12:00' },
      { weekday: 'th', start: '14:00', end: '18:00' },
    ]);
    const body = bodyOf(fixed);
    expect(body?.fixedTime).toHaveLength(2);
    expect(body?.duration).toBeUndefined();
    // Daily: one slot, without a day; a day never filled starts 9:00–10:00.
    expect(fixedTimeOf({ ...fixed, frequency: 'daily', slots: {} })).toEqual([{ weekday: null, start: '09:00', end: '10:00' }]);
    // Without a fixed time, none is sent.
    expect(fixedTimeOf(FORM)).toBeNull();
    expect(recurrenceOf(FORM)?.fixedTime).toBeUndefined();
    // A series at a fixed time fills the form with its slots.
    const value = formValueOf(series({ fixedTime: [{ weekday: 'mo', start: '09:00', end: '12:00' }] }));
    expect(value.fixedTime).toBe(true);
    expect(value.slots).toEqual({ mo: { start: '09:00', end: '12:00' } });
    expect(formValueOf(series({ frequency: 'daily', fixedTime: [{ weekday: null, start: '08:00', end: '08:30' }] })).slots).toEqual({
      all: { start: '08:00', end: '08:30' },
    });
    expect(formValueOf(series()).fixedTime).toBe(false);
  });

  it('measures a slot, which ends after it starts', () => {
    expect(slotMinutes({ start: '09:00', end: '12:00' })).toBe(180);
    expect(slotMinutes({ start: '14:15', end: '15:00' })).toBe(45);
    for (const wrong of [
      { start: '12:00', end: '09:00' },
      { start: '09:00', end: '09:00' },
      { start: '9:00', end: '10:00' },
      { start: '09:00', end: '24:00' },
      { start: '', end: '10:00' },
    ]) {
      expect(slotValid(wrong)).toBe(false);
      expect(slotMinutes(wrong)).toBe(0);
    }
  });

  it('names days and weeks of the month from local dates', () => {
    expect(weekdayOf('2026-11-09')).toBe('mo');
    expect(weekdayOf('2026-11-15')).toBe('su');
    expect(weekdayDate('th')).toBe('2026-11-12');
    expect([1, 7, 8, 28, 29, 31].map((d) => monthWeekOf(`2026-10-${String(d).padStart(2, '0')}`))).toEqual([1, 1, 2, 4, -1, -1]);
  });
});

describe('the sentence of a series', () => {
  it('tells how it repeats', () => {
    expect(summaryOf(series())).toEqual({ textKey: 'recurrence.every.weekly.one', n: 1, weekdays: ['mo', 'th'] });
    expect(summaryOf(series({ weekdays: [], interval: 2 }))).toEqual({ textKey: 'recurrence.every.weekly.many', n: 2, weekdays: ['mo'] });
    expect(summaryOf(series({ frequency: 'monthly', monthWeek: 2, monthWeekday: 'tu' }))).toEqual({
      textKey: 'recurrence.every.monthly.oneWeekday',
      n: 1,
      week: 'recurrence.week.2',
      weekdays: ['tu'],
    });
    expect(summaryOf(series({ frequency: 'monthly', monthDay: 15, interval: 3 }))).toEqual({
      textKey: 'recurrence.every.monthly.manyDay',
      n: 3,
      day: 15,
      weekdays: [],
    });
    expect(summaryOf(series({ frequency: 'daily' }))).toEqual({ textKey: 'recurrence.every.daily.one', n: 1, weekdays: [] });
  });
});

async function settle(rounds = 3): Promise<void> {
  for (let i = 0; i < rounds; i++) {
    await new Promise((resolve) => setTimeout(resolve, 20));
    TestBed.tick();
  }
}

const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim();

/** The last request to `url` once the form is quiet, the earlier ones answered with `stale`. */
async function latest(http: HttpTestingController, url: string, stale: object): Promise<TestRequest> {
  await new Promise((resolve) => setTimeout(resolve, 350));
  await settle();
  // `match` takes every request to `url` out of the queue at once.
  const all = http.match(url);
  if (all.length === 0) return sent(http, url);
  for (const earlier of all.slice(0, -1)) if (!earlier.cancelled) earlier.flush(stale);
  return all[all.length - 1];
}

/** The request to `url`, once it is sent (the preview waits for the form to be quiet). */
async function sent(http: HttpTestingController, url: string): Promise<TestRequest> {
  for (let i = 0; i < 60; i++) {
    const [request] = http.match(url);
    if (request) return request;
    await settle(1);
  }
  return http.expectOne(url);
}

const ISSUE_FORM = {
  types: [
    { id: 't-epic', key: 'epic', label: 'Epic', color: 'epic', icon: 'bolt', isSubtask: false, parentIds: [], labelTranslations: {} },
    { id: 't-story', key: 'story', label: 'Story', color: 'story', icon: 'bookmark', isSubtask: false, parentIds: [], labelTranslations: {} },
    { id: 't-task', key: 'task', label: 'Task', color: 'task', icon: 'check_box', isSubtask: false, parentIds: [], labelTranslations: {} },
    { id: 't-sub', key: 'subtask', label: 'Sub-task', color: 'task', icon: 'subdirectory', isSubtask: true, parentIds: [], labelTranslations: {} },
  ],
} as unknown as IssueForm;

const PREVIEW = '/api/v1/recurring-series/preview?limit=6';

describe('SeriesDialog', () => {
  async function open() {
    const closed: unknown[] = [];
    TestBed.configureTestingModule({
      providers: [
        provideApi(),
        provideHttpClientTesting(),
        provideI18nTesting(),
        provideMaterialDefaults(),
        { provide: MatDialogRef, useValue: { close: (value: unknown) => closed.push(value) } },
        { provide: MAT_DIALOG_DATA, useValue: { projectId: 'p1', projectKey: 'RUN', projectName: 'Operations' } satisfies SeriesDialogData },
      ],
    });
    const http = TestBed.inject(HttpTestingController);
    const fixture = TestBed.createComponent(SeriesDialog);
    const host = fixture.nativeElement as HTMLElement;
    await settle();
    http.expectOne('/api/v1/projects/RUN/issue-form').flush(ISSUE_FORM);
    for (const search of http.match((r) => r.url === '/api/v1/resources')) search.flush({ items: [], nextCursor: null });
    await settle();
    return { http, host, closed, fixture };
  }

  afterEach(() => TestBed.inject(HttpTestingController).verify({ ignoreCancelled: true }));

  async function type(host: HTMLElement, selector: string, value: string): Promise<void> {
    const input = host.querySelector(selector) as HTMLInputElement;
    input.value = value;
    input.dispatchEvent(new Event('input'));
    input.dispatchEvent(new Event('blur'));
    await settle();
  }

  it('previews the occurrences and the rule as the form changes, and removes one', async () => {
    const { http, host } = await open();
    const today = todayIn(TestBed.inject(LocaleService).timeZone());
    // Weekly on the start's day by default, Task chosen, epics and sub-tasks left out.
    const first = await sent(http, PREVIEW);
    expect(first.request.body).toEqual({
      frequency: 'weekly',
      interval: 1,
      startsOn: today,
      weekdays: [weekdayOf(today)],
      nonWorkingDay: 'next',
      resourceIds: [],
      exceptions: [],
    });
    first.flush({ rule: 'FREQ=WEEKLY', occurrences: [], more: false });
    await settle();

    // Monday and Thursday: the start's day off, Monday and Thursday on.
    const days = Array.from(host.querySelectorAll('button.day'));
    expect(days.map((b) => b.getAttribute('aria-label'))).toEqual(['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday']);
    for (const day of ['mo', 'th']) if (weekdayOf(today) !== day) (days[day === 'mo' ? 0 : 3] as HTMLElement).click();
    await settle();
    if (!['mo', 'th'].includes(weekdayOf(today))) {
      (days[['mo', 'tu', 'we', 'th', 'fr', 'sa', 'su'].indexOf(weekdayOf(today))] as HTMLElement).click();
      await settle();
    }
    expect(days.map((b) => b.getAttribute('aria-pressed'))).toEqual(['true', 'false', 'false', 'true', 'false', 'false', 'false']);
    const empty = { rule: '', occurrences: [], more: false };
    let request = await latest(http, PREVIEW, empty);
    expect(request.request.body.weekdays).toEqual(['mo', 'th']);
    request.flush({
      rule: 'FREQ=WEEKLY;BYDAY=MO,TH',
      occurrences: [
        { date: '2026-12-21', plannedDate: '2026-12-21' },
        { date: '2026-12-28', plannedDate: '2026-12-25' },
      ],
      more: true,
    });
    await settle();
    expect(text(host.querySelector('.rule code'))).toBe('FREQ=WEEKLY;BYDAY=MO,TH');
    const rows = Array.from(host.querySelectorAll('li.occurrence'));
    expect(rows.map((li) => text(li.querySelector('.date')))).toEqual(['Mon, Dec 21, 2026', 'Mon, Dec 28, 2026']);
    expect(text(rows[1].querySelector('.moved'))).toBe('Moved from Fri, Dec 25');
    expect(text(host.querySelector('mat-select[formcontrolname="typeId"]'))).toBe('Task');
    // What happens to a missed occurrence (L11-US05): stays open by default.
    expect(text(host.querySelector('mat-select[formcontrolname="missed"]'))).toBe('Keep it open, marked late, and alert its assignee');
    expect(await axeViolations(host)).toEqual([]);

    // One removed: its rule date goes to the exceptions, restorable.
    (rows[1].querySelector('button.remove-occurrence') as HTMLElement).click();
    await settle();
    request = await latest(http, PREVIEW, empty);
    expect(request.request.body.exceptions).toEqual(['2026-12-25']);
    request.flush({ rule: 'FREQ=WEEKLY;BYDAY=MO,TH', occurrences: [], more: false });
    await settle();
    expect(text(host.querySelector('.removed mat-chip'))).toContain('Dec 25, 2026');
    expect(text(host.querySelector('.preview-note'))).toBe('No occurrence: no working day matches the rule.');
  });

  it('creates the series, then closes with it', async () => {
    const { http, host, closed } = await open();
    (await sent(http, PREVIEW)).flush({ rule: 'FREQ=WEEKLY', occurrences: [], more: false });
    await type(host, 'input[formcontrolname="summary"]', 'Weekly on-call duty');
    await type(host, 'input[formcontrolname="duration"]', '3h');
    for (const preview of http.match(PREVIEW)) preview.flush({ rule: 'FREQ=WEEKLY', occurrences: [], more: false });
    (host.querySelector('button.save') as HTMLElement).click();
    await settle();
    const created = await sent(http, '/api/v1/nodes/p1/recurring-series');
    expect(created.request.method).toBe('POST');
    expect(created.request.body).toMatchObject({ summary: 'Weekly on-call duty', typeId: 't-task', duration: '3h', frequency: 'weekly', missed: 'stay_open' });
    created.flush(series());
    await settle();
    expect(closed).toEqual([series()]);
    for (const preview of http.match(PREVIEW)) preview.flush({ rule: 'FREQ=WEEKLY', occurrences: [], more: false });
  });

  it('checks the capacity over the horizon, marks the conflicting occurrences, and forces a refused overload', async () => {
    const { http, host, closed } = await open();
    const empty = { rule: 'FREQ=WEEKLY', occurrences: [], more: false, capacity: null };
    (await sent(http, PREVIEW)).flush(empty);
    // A resource chosen: its chip in the grid, the search field beside it.
    const search = host.querySelector('.resources-field input') as HTMLInputElement;
    search.focus();
    search.value = 'Cam';
    search.dispatchEvent(new Event('input'));
    await new Promise((resolve) => setTimeout(resolve, 300));
    await settle();
    for (const found of http.match((r) => r.url === '/api/v1/resources')) {
      found.flush({ items: [{ id: 'r1', kind: 'person', displayName: 'Camille Martin', active: true }], nextCursor: null });
    }
    await settle();
    (document.querySelector('mat-option') as HTMLElement).click();
    await settle();
    expect(text(host.querySelector('mat-chip-row'))).toContain('Camille Martin');
    // The search cleared asks again.
    await new Promise((resolve) => setTimeout(resolve, 300));
    await settle();
    for (const found of http.match((r) => r.url === '/api/v1/resources')) found.flush({ items: [], nextCursor: null });
    await type(host, 'input[formcontrolname="summary"]', 'Weekly on-call duty');
    await type(host, 'input[formcontrolname="duration"]', '3h');
    // With a valid duration, the preview checks the capacity.
    const request = await latest(http, PREVIEW, empty);
    expect(request.request.body.duration).toBe('3h');
    const over = (date: string) => ({
      date,
      plannedMinutes: 660,
      availableMinutes: 420,
      limitMinutes: 420,
      resourceId: 'r1',
      resourceName: 'Camille Martin',
    });
    request.flush({
      rule: 'FREQ=WEEKLY',
      occurrences: [
        { date: '2026-12-21', plannedDate: '2026-12-21', conflict: false },
        { date: '2026-12-28', plannedDate: '2026-12-28', conflict: true },
      ],
      more: true,
      capacity: {
        from: '2026-12-21',
        through: '2027-12-20',
        endless: true,
        occurrences: 53,
        mode: 'blocking',
        conflicts: [over('2026-12-28'), over('2027-06-21')],
        conflictCount: 2,
      },
    });
    await settle();
    expect(text(host.querySelector('.capacity-line mat-icon'))).toBe('warning');
    expect(text(host.querySelector('.capacity-line span'))).toBe('Capacity checked over 12 months: 2 conflicts.');
    const lines = Array.from(host.querySelectorAll('.capacity .conflicts li')).map((li) => text(li));
    expect(lines).toHaveLength(2);
    expect(lines[0]).toMatch(/^Camille Martin · Mon, Dec 28: /);
    expect(text(host.querySelector('.capacity-note'))).toBe('Creating the series will be refused unless the overload is forced.');
    // The occurrence concerned says it in words and with an icon, not only in color.
    const rows = Array.from(host.querySelectorAll('li.occurrence'));
    expect(rows.map((li) => li.classList.contains('conflict'))).toEqual([false, true]);
    expect(text(rows[1].querySelector('.over'))).toBe('Over capacity');
    expect(text(rows[1].querySelector('mat-icon'))).toBe('warning');
    expect(await axeViolations(host)).toEqual([]);

    // Refused on save: the days listed, forced by a member allowed to.
    (host.querySelector('button.save') as HTMLElement).click();
    await settle();
    (await sent(http, '/api/v1/nodes/p1/recurring-series')).flush(
      {
        code: 'workload.overload',
        status: 409,
        title: 'Overload',
        overload: { days: [over('2026-12-28')], forceable: true },
      },
      { status: 409, statusText: 'Conflict', headers: { 'content-type': 'application/problem+json' } },
    );
    await settle();
    const refusal = host.querySelector('.refusal');
    expect(text(refusal?.querySelector('.refusal-line'))).toContain('or force the overload');
    expect(text(refusal?.querySelector('li'))).toMatch(/^Camille Martin · /);
    expect((host.querySelector('button.save') as HTMLButtonElement).disabled).toBe(true);
    (host.querySelector('button.force') as HTMLElement).click();
    await settle();
    const forced = await sent(http, '/api/v1/nodes/p1/recurring-series');
    expect(forced.request.body).toMatchObject({ summary: 'Weekly on-call duty', force: true });
    forced.flush(series());
    await settle();
    expect(closed).toEqual([series()]);
    for (const preview of http.match(PREVIEW)) preview.flush(empty);
  });

  it('refuses an incomplete form before asking, and shows the API’s refusals on their fields', async () => {
    const { http, host, closed } = await open();
    (await sent(http, PREVIEW)).flush({ rule: 'FREQ=WEEKLY', occurrences: [], more: false });
    (host.querySelector('button.save') as HTMLElement).click();
    await settle();
    expect(http.match('/api/v1/nodes/p1/recurring-series')).toEqual([]);
    expect(host.querySelectorAll('mat-error').length).toBeGreaterThanOrEqual(2);

    await type(host, 'input[formcontrolname="summary"]', 'On call');
    await type(host, 'input[formcontrolname="duration"]', '3h');
    for (const preview of http.match(PREVIEW)) preview.flush({ rule: 'FREQ=WEEKLY', occurrences: [], more: false });
    (host.querySelector('button.save') as HTMLElement).click();
    await settle();
    (await sent(http, '/api/v1/nodes/p1/recurring-series')).flush(
      {
        code: 'validation_failed',
        status: 400,
        title: 'Validation failed',
        errors: [
          { field: 'durationMinutes', code: 'out_of_range' },
          { field: 'resourceIds', code: 'unknown_resource' },
        ],
      },
      { status: 400, statusText: 'Bad Request', headers: { 'content-type': 'application/problem+json' } },
    );
    await settle();
    const duration = host.querySelector('input[formcontrolname="duration"]')?.closest('mat-form-field');
    expect(text(duration?.querySelector('mat-error'))).toBe('The value is out of the allowed range.');
    expect(text(host.querySelector('.message.error'))).toBe('This resource does not exist or is inactive.');
    expect(closed).toEqual([]);
    for (const preview of http.match(PREVIEW)) preview.flush({ rule: 'FREQ=WEEKLY', occurrences: [], more: false });
  });

  it('books a fixed time: a slot per day instead of the duration, overlaps named, a refused save listed (L11-US06)', async () => {
    const { http, host, closed } = await open();
    const today = todayIn(TestBed.inject(LocaleService).timeZone());
    const empty = { rule: 'FREQ=WEEKLY', occurrences: [], more: false, capacity: null, slots: null };
    (await sent(http, PREVIEW)).flush(empty);
    expect(host.querySelector('fieldset.slot')).toBeNull();
    expect(host.querySelector('input[formcontrolname="duration"]')).not.toBeNull();
    // Fixed time: the duration gives way to a slot for the day the series repeats on.
    (host.querySelector('.fixed-toggle button') as HTMLElement).click();
    await settle();
    expect(host.querySelector('input[formcontrolname="duration"]')).toBeNull();
    const slots = Array.from(host.querySelectorAll('fieldset.slot'));
    expect(slots).toHaveLength(1);
    const day = host.querySelector('button.day[aria-pressed="true"]')?.getAttribute('aria-label');
    expect(text(slots[0].querySelector('legend'))).toBe(day);
    expect(text(slots[0].querySelector('.slot-length'))).toBe('1h');
    // A slot ends after it starts.
    await type(host, 'fieldset.slot input[formcontrolname="start"]', '14:00');
    await type(host, 'fieldset.slot input[formcontrolname="end"]', '13:00');
    expect(text(slots[0].querySelector('mat-error'))).toBe('Ends after it starts');
    expect(text(slots[0].querySelector('.slot-length'))).toBe('');
    await type(host, 'fieldset.slot input[formcontrolname="end"]', '18:00');
    expect(text(slots[0].querySelector('.slot-length'))).toBe('4h');
    await type(host, 'input[formcontrolname="summary"]', 'On-call duty');

    // The preview checks the slots: each occurrence shows its time, an overlap names the booking.
    const request = await latest(http, PREVIEW, empty);
    expect(request.request.body.fixedTime).toEqual([{ weekday: weekdayOf(today), start: '14:00', end: '18:00' }]);
    expect(request.request.body.duration).toBeUndefined();
    const overlap = {
      date: '2026-12-24',
      start: '14:00',
      end: '18:00',
      resourceId: 'r1',
      resourceName: 'Camille Martin',
      busy: false,
      withSummary: 'Architecture review',
      withIssueId: 'i42',
      withIssueKey: 'RUN-42',
      withStartsAt: '2026-12-24T13:00:00Z',
      withEndsAt: '2026-12-24T14:00:00Z',
    };
    // A booking of a project the user does not see: its times only.
    const hidden = { ...overlap, date: '2026-12-31', busy: true, withSummary: '', withIssueId: null, withIssueKey: null };
    request.flush({
      rule: 'FREQ=WEEKLY',
      occurrences: [
        { date: '2026-12-17', plannedDate: '2026-12-17', conflict: false, start: '14:00', end: '18:00', overlaps: null },
        { date: '2026-12-24', plannedDate: '2026-12-24', conflict: false, start: '14:00', end: '18:00', overlaps: overlap },
        { date: '2026-12-31', plannedDate: '2026-12-31', conflict: false, start: '14:00', end: '18:00', overlaps: hidden },
      ],
      more: true,
      capacity: null,
      slots: { conflicts: [overlap, hidden], conflictCount: 2 },
    });
    await settle();
    const rows = Array.from(host.querySelectorAll('li.occurrence'));
    expect(rows.map((li) => text(li.querySelector('.slot-time')))).toEqual(['14:00 → 18:00', '14:00 → 18:00', '14:00 → 18:00']);
    expect(rows.map((li) => li.classList.contains('conflict'))).toEqual([false, true, true]);
    expect(text(rows[1].querySelector('mat-icon'))).toBe('event_busy');
    expect(text(rows[1].querySelector('.over'))).toBe('Overlaps “Architecture review”');
    expect(text(rows[2].querySelector('.over'))).toBe('Overlaps “Busy (confidential)”');
    expect(text(host.querySelector('.slot-check .capacity-line span'))).toBe('Time slots checked: 2 conflicts.');
    expect(text(host.querySelectorAll('.slot-check .conflicts li')[1])).toContain('overlaps “Busy (confidential)”');
    expect(text(host.querySelector('.slot-check .conflicts li'))).toMatch(
      /^On Thu, Dec 24, the slot 14:00–18:00 overlaps “RUN-42 Architecture review” \(.+–.+\) of Camille Martin\.$/,
    );
    expect(text(host.querySelector('.slot-check .capacity-note'))).toContain('cannot be saved');
    expect(await axeViolations(host)).toEqual([]);

    // Refused on save, never forced: the slots listed until the form changes.
    (host.querySelector('button.save') as HTMLElement).click();
    await settle();
    const saved = await sent(http, '/api/v1/nodes/p1/recurring-series');
    expect(saved.request.body).toMatchObject({ summary: 'On-call duty', fixedTime: [{ start: '14:00', end: '18:00' }] });
    expect(saved.request.body.duration).toBeUndefined();
    saved.flush(
      { code: 'time_slot.conflict', status: 409, title: 'Conflict', slots: { conflicts: [overlap], conflictCount: 1 } },
      { status: 409, statusText: 'Conflict', headers: { 'content-type': 'application/problem+json' } },
    );
    await settle();
    const refusal = host.querySelector('.slot-refusal');
    expect(text(refusal?.querySelector('.refusal-line'))).toContain('these slots overlap another booking');
    expect(text(refusal?.querySelector('li'))).toMatch(/“RUN-42 Architecture review”/);
    expect(host.querySelector('button.force')).toBeNull();
    expect((host.querySelector('button.save') as HTMLButtonElement).disabled).toBe(true);
    expect(closed).toEqual([]);
    // Another time answers it.
    await type(host, 'fieldset.slot input[formcontrolname="start"]', '15:00');
    expect(host.querySelector('.slot-refusal')).toBeNull();
    expect((host.querySelector('button.save') as HTMLButtonElement).disabled).toBe(false);
    for (const preview of http.match(PREVIEW)) preview.flush(empty);
  });
});

describe('SeriesCard', () => {
  async function open(list: RecurringSeriesList) {
    TestBed.configureTestingModule({
      providers: [provideRouter([]), provideApi(), provideHttpClientTesting(), provideI18nTesting(), provideMaterialDefaults()],
    });
    const http = TestBed.inject(HttpTestingController);
    const fixture = TestBed.createComponent(SeriesCard);
    fixture.componentRef.setInput('projectId', 'p1');
    fixture.componentRef.setInput('projectKey', 'RUN');
    fixture.componentRef.setInput('projectName', 'Operations');
    await settle();
    http.expectOne('/api/v1/nodes/p1/recurring-series').flush(list);
    await settle();
    return { http, host: fixture.nativeElement as HTMLElement };
  }

  afterEach(async () => {
    TestBed.inject(MatDialog).closeAll();
    await new Promise((resolve) => setTimeout(resolve, 50));
    TestBed.inject(HttpTestingController).verify({ ignoreCancelled: true });
  });

  it('lists the series with how they repeat, from when, how long and who', async () => {
    const { host } = await open({
      items: [series(), series({ id: 's2', summary: 'Month-end close', frequency: 'monthly', weekdays: [], monthWeek: -1, monthWeekday: 'fr', count: 12, resources: [] })],
      canCreate: true,
    });
    const items = Array.from(host.querySelectorAll('li.series'));
    expect(items.map((li) => text(li.querySelector('.name')))).toEqual(['Weekly on-call duty', 'Month-end close']);
    expect(items[0].querySelector('a.name')?.getAttribute('href')).toBe('/recurring-series/s1');
    expect(Array.from(items[0].querySelectorAll('.rule > span')).map((s) => text(s))).toEqual(['Every week on', 'Monday, Thursday']);
    expect(Array.from(items[0].querySelectorAll('.meta > span')).map((s) => text(s))).toEqual(['From Nov 9, 2026', '3 h', 'Camille Martin']);
    expect(Array.from(items[1].querySelectorAll('.rule > span')).map((s) => text(s))).toEqual(['Every month on the last', 'Friday']);
    expect(text(items[1].querySelector('.meta > span:nth-child(2)'))).toBe('12 occurrences');
    expect(text(host.querySelector('button.create'))).toBe('event_repeat New recurring task');
    expect(await axeViolations(host)).toEqual([]);
  });

  it('offers no creation to those who may not, and says when there is none', async () => {
    const { host } = await open({ items: [], canCreate: false });
    expect(host.querySelector('button.create')).toBeNull();
    expect(text(host.querySelector('.empty'))).toBe('No recurring task in this project.');
  });

  it('opens the dialog to create one', async () => {
    const { http, host } = await open({ items: [], canCreate: true });
    (host.querySelector('button.create') as HTMLElement).click();
    await settle();
    expect(text(document.querySelector('mat-dialog-container h2'))).toBe('New recurring task');
    for (const request of http.match(() => true)) {
      if (request.request.url.endsWith('/issue-form')) request.flush(ISSUE_FORM);
      else if (request.request.url.endsWith('/resources')) request.flush({ items: [], nextCursor: null });
      else request.flush({ rule: 'FREQ=WEEKLY', occurrences: [], more: false });
    }
    await settle();
  });
});

function ticket(id: string, date: string, rest: object = {}) {
  return {
    id,
    key: `RUN-${id}`,
    summary: 'Weekly on-call duty',
    status: { id: 'st1', key: 'todo', label: 'To do', category: 'todo' },
    date,
    occurrenceDate: date,
    assignee: { id: 'a1', name: 'Camille Martin' },
    ...rest,
  };
}

describe('SeriesPage', () => {
  async function open() {
    TestBed.configureTestingModule({
      providers: [
        provideRouter([{ path: 'recurring-series/:id', component: SeriesPage }], withComponentInputBinding()),
        provideApi(),
        provideHttpClientTesting(),
        provideI18nTesting(),
        provideMaterialDefaults(),
      ],
    });
    const http = TestBed.inject(HttpTestingController);
    const harness = await RouterTestingHarness.create();
    await harness.navigateByUrl('/recurring-series/s1');
    await settle();
    return { http, host: () => harness.routeNativeElement as HTMLElement };
  }

  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('shows the series, its upcoming occurrence tickets and its past ones', async () => {
    const { http, host } = await open();
    http.expectOne('/api/v1/recurring-series/s1').flush(series({ count: 20, resources: [{ id: 'r1', name: 'Camille Martin', active: true }] }));
    http
      .expectOne('/api/v1/recurring-series/s1/occurrences?when=upcoming&limit=50')
      .flush({ items: [ticket('12', '2026-12-09'), ticket('13', '2026-12-10', { date: '2026-12-11', assignee: null })] });
    http.expectOne('/api/v1/recurring-series/s1/occurrences?when=past&limit=50').flush({ items: [] });
    await settle();
    expect(text(host().querySelector('h1'))).toBe('event_repeat Weekly on-call duty');
    expect(host().querySelector('nav.eyebrow a')?.getAttribute('href')).toBe('/nodes/p1');
    const details = Array.from(host().querySelectorAll('.details dd')).map((dd) => text(dd));
    expect(details).toEqual([
      'Every week on Monday, Thursday',
      'From Nov 9, 2026 · 20 occurrences',
      '3 h',
      'Move to the next working day',
      'Keep it open, marked late, and alert its assignee',
      'Camille Martin',
      'Europe/Paris',
    ]);
    const rows = Array.from(host().querySelectorAll('section.occurrences')[0].querySelectorAll('tbody tr')).map((tr) =>
      Array.from(tr.querySelectorAll('td')).map((td) => text(td)),
    );
    expect(rows).toEqual([
      ['Wed, Dec 9, 2026', 'RUN-12', 'Status: To do', 'Camille Martin'],
      ['Fri, Dec 11, 2026', 'RUN-13', 'Status: To do', '—'],
    ]);
    expect(host().querySelector('tbody a')?.getAttribute('href')).toBe('/issues/RUN-12');
    expect(text(host().querySelectorAll('section.occurrences')[1].querySelector('.empty'))).toBe('No past occurrence yet.');
    expect(await axeViolations(host())).toEqual([]);
  });

  it('offers to change or delete it to those who may, and tells detached occurrences (L11-US04)', async () => {
    const { http, host } = await open();
    http.expectOne('/api/v1/recurring-series/s1').flush(series({ canChange: true }));
    http
      .expectOne('/api/v1/recurring-series/s1/occurrences?when=upcoming&limit=50')
      .flush({
        items: [
          ticket('12', '2026-12-09', { detached: true, late: true }),
          ticket('13', '2026-12-10', { detached: false, notDone: true }),
        ],
      });
    http.expectOne('/api/v1/recurring-series/s1/occurrences?when=past&limit=50').flush({ items: [] });
    await settle();
    expect(Array.from(host().querySelectorAll('.actions button')).map((b) => text(b))).toEqual(['edit_calendar Change', 'event_busy Delete…']);
    const rows = Array.from(host().querySelectorAll('section.occurrences')[0].querySelectorAll('tbody tr'));
    expect(text(rows[0].querySelector('.detached'))).toBe('Detached');
    expect(rows[1].querySelector('.detached')).toBeNull();
    // Missed (L11-US05): late, or closed as not done, said in words.
    expect(text(rows[0].querySelector('ui-status-chip.late'))).toBe('Status: Late');
    expect(text(rows[1].querySelector('ui-status-chip.not-done'))).toBe('Status: Not done');
    expect(await axeViolations(host())).toEqual([]);
  });

  it('shows the fixed time instead of the duration (L11-US06)', async () => {
    const { http, host } = await open();
    http.expectOne('/api/v1/recurring-series/s1').flush(
      series({
        fixedTime: [
          { weekday: 'mo', start: '09:00', end: '12:00' },
          { weekday: 'th', start: '14:00', end: '18:00' },
        ],
      }),
    );
    http.expectOne('/api/v1/recurring-series/s1/occurrences?when=upcoming&limit=50').flush({ items: [] });
    http.expectOne('/api/v1/recurring-series/s1/occurrences?when=past&limit=50').flush({ items: [] });
    await settle();
    const terms = Array.from(host().querySelectorAll('.details dt')).map((dt) => text(dt));
    expect(terms).toContain('Fixed time');
    expect(terms).not.toContain('Duration of an occurrence');
    expect(Array.from(host().querySelectorAll('.details .fixed-time .slot')).map((slot) => text(slot))).toEqual([
      'Monday 09:00 → 12:00',
      'Thursday 14:00 → 18:00',
    ]);
    expect(await axeViolations(host())).toEqual([]);
  });

  it('tells when the series cannot be read', async () => {
    const { http, host } = await open();
    http
      .expectOne('/api/v1/recurring-series/s1')
      .flush({ code: 'not_found', status: 404, title: 'Not found' }, { status: 404, statusText: 'Not Found', headers: { 'content-type': 'application/problem+json' } });
    for (const request of http.match(() => true)) request.flush({ items: [] });
    await settle();
    expect(host().querySelector('ui-error-state')).not.toBeNull();
  });
});

describe('ResourceSeries', () => {
  async function open(items: RecurringSeries[]) {
    TestBed.configureTestingModule({
      providers: [provideRouter([]), provideApi(), provideHttpClientTesting(), provideI18nTesting(), provideMaterialDefaults()],
    });
    const http = TestBed.inject(HttpTestingController);
    const fixture = TestBed.createComponent(ResourceSeries);
    fixture.componentRef.setInput('resourceId', 'r1');
    await settle();
    http.expectOne('/api/v1/resources/r1/recurring-series').flush({ items });
    await settle();
    return fixture.nativeElement as HTMLElement;
  }

  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('lists the series of the resource with their project', async () => {
    const host = await open([series()]);
    const item = host.querySelector('li.series')!;
    expect(text(item.querySelector('.name'))).toBe('Weekly on-call duty');
    expect(text(item.querySelector('.meta a'))).toBe('Operations');
    expect(text(item.querySelector('.rule'))).toBe('Every week on Monday, Thursday');
    expect(await axeViolations(host)).toEqual([]);
  });

  it('says when it takes part in none', async () => {
    const host = await open([]);
    expect(text(host.querySelector('ui-empty-state'))).toContain('No recurring task');
  });
});

describe('SeriesScopeDialog', () => {
  function open(data: ScopeDialogData) {
    const closed: unknown[] = [];
    TestBed.configureTestingModule({
      providers: [
        provideI18nTesting(),
        provideMaterialDefaults(),
        { provide: MatDialogRef, useValue: { close: (value: unknown) => closed.push(value) } },
        { provide: MAT_DIALOG_DATA, useValue: data },
      ],
    });
    const fixture = TestBed.createComponent(SeriesScopeDialog);
    fixture.detectChanges();
    return { host: fixture.nativeElement as HTMLElement, closed, fixture };
  }

  it('offers this occurrence, the following ones or all from a ticket', async () => {
    const { host, closed, fixture } = open({ action: 'change', occurrenceDate: '2027-02-08', today: '2027-02-03' });
    await settle();
    const options = Array.from(host.querySelectorAll('mat-radio-button')).map((r) => text(r));
    expect(options).toEqual(['This occurrence only (Monday, February 8)', 'This one and the following ones, from February 8', 'All occurrences']);
    expect(text(host.querySelector('.note'))).toBe('Past and completed occurrences are kept, as are those edited on their own.');
    expect(await axeViolations(host)).toEqual([]);
    (host.querySelector('button.confirm') as HTMLElement).click();
    expect(closed).toEqual([{ scope: 'this', occurrenceDate: '2027-02-08' }]);
    (host.querySelectorAll('mat-radio-button input')[1] as HTMLElement).click();
    fixture.detectChanges();
    (host.querySelector('button.confirm') as HTMLElement).click();
    expect(closed[1]).toEqual({ scope: 'following', occurrenceDate: '2027-02-08' });
  });

  it('asks the first day of the following ones from the series page, and deletes all', async () => {
    const { host, closed, fixture } = open({ action: 'delete', today: '2027-02-03' });
    await settle();
    expect(text(host.querySelector('h2'))).toBe('Which occurrences do you delete?');
    expect(Array.from(host.querySelectorAll('mat-radio-button')).map((r) => text(r))).toEqual(['The occurrences from a day on', 'All occurrences']);
    expect(Array.from(host.querySelectorAll('.note')).map((n) => text(n))[1]).toContain('nobody worked on are deleted');
    (host.querySelector('button.confirm') as HTMLElement).click();
    expect(closed).toEqual([{ scope: 'all' }]);
    (host.querySelectorAll('mat-radio-button input')[0] as HTMLElement).click();
    fixture.detectChanges();
    await settle();
    expect(host.querySelector('input[formcontrolname="from"]')).not.toBeNull();
    expect(await axeViolations(host)).toEqual([]);
    (host.querySelector('button.confirm') as HTMLElement).click();
    expect(closed[1]).toEqual({ scope: 'following', occurrenceDate: '2027-02-03' });
  });
});

describe('SeriesDialog changing a series', () => {
  it('fills the form, asks the scope, and changes the series', async () => {
    const closed: unknown[] = [];
    const asked: unknown[] = [];
    TestBed.configureTestingModule({
      providers: [
        provideApi(),
        provideHttpClientTesting(),
        provideI18nTesting(),
        provideMaterialDefaults(),
        { provide: MatDialogRef, useValue: { close: (value: unknown) => closed.push(value) } },
        {
          provide: MAT_DIALOG_DATA,
          useValue: {
            projectId: 'p1',
            projectKey: 'RUN',
            projectName: 'Operations',
            series: series({ priority: 'high', version: 4 }),
            occurrenceDate: '2026-12-14',
          } satisfies SeriesDialogData,
        },
      ],
    });

    const http = TestBed.inject(HttpTestingController);
    const fixture = TestBed.createComponent(SeriesDialog);
    const host = fixture.nativeElement as HTMLElement;
    await settle();
    http.expectOne('/api/v1/projects/RUN/issue-form').flush(ISSUE_FORM);
    for (const search of http.match((r) => r.url === '/api/v1/resources')) search.flush({ items: [], nextCursor: null });
    await settle();
    // Previewed as a change: the series' own load and slots left out of the checks.
    const changing = `${PREVIEW}&seriesId=s1`;
    const preview = await sent(http, changing);
    expect(preview.request.body).toMatchObject({ weekdays: ['mo', 'th'], startsOn: '2026-11-09', duration: '3h', resourceIds: ['r1'] });
    preview.flush({ rule: 'FREQ=WEEKLY;BYDAY=MO,TH', occurrences: [], more: false, capacity: null });
    await settle();
    expect(text(host.querySelector('h2'))).toBe('Change the recurring task');
    expect((host.querySelector('input[formcontrolname="summary"]') as HTMLInputElement).value).toBe('Weekly on-call duty');
    expect(text(host.querySelector('mat-chip-row'))).toContain('Camille Martin');
    expect(text(host.querySelector('button.save'))).toBe('Save the changes…');
    expect(await axeViolations(host)).toEqual([]);

    // The dialog's own module provides the MatDialog it opens the scope with.
    const dialog = fixture.debugElement.injector.get(MatDialog);
    vi.spyOn(dialog, 'open').mockImplementation((_: unknown, config?: { data?: unknown }) => {
      asked.push(config?.data);
      return { afterClosed: () => of({ scope: 'following', occurrenceDate: '2026-12-14' }) } as unknown as ReturnType<MatDialog['open']>;
    });
    (host.querySelector('button.save') as HTMLElement).click();
    await settle();
    expect(asked).toEqual([{ action: 'change', occurrenceDate: '2026-12-14', today: todayIn('Europe/Paris') }]);
    const changed = await sent(http, '/api/v1/recurring-series/s1?scope=following&occurrenceDate=2026-12-14');
    expect(changed.request.method).toBe('PATCH');
    expect(changed.request.headers.get('If-Match')).toBe('"4"');
    // The time zone and priority the form does not show are kept.
    expect(changed.request.body).toMatchObject({ summary: 'Weekly on-call duty', timeZone: 'Europe/Paris', priority: 'high', duration: '3h' });
    changed.flush(series({ id: 's2' }));
    await settle();
    expect(closed).toEqual([series({ id: 's2' })]);
    for (const request of http.match(changing)) request.flush({ rule: '', occurrences: [], more: false, capacity: null });
  });
});

describe('OccurrenceBadge', () => {
  async function open(link: { detached: boolean }, canChange: boolean) {
    TestBed.configureTestingModule({
      providers: [provideRouter([]), provideApi(), provideHttpClientTesting(), provideI18nTesting(), provideMaterialDefaults()],
    });
    const http = TestBed.inject(HttpTestingController);
    const fixture = TestBed.createComponent(OccurrenceBadge);
    fixture.componentRef.setInput('series', { id: 's1', summary: 'Weekly on-call duty', occurrenceDate: '2026-12-14', ...link });
    await settle();
    if (!link.detached) http.expectOne('/api/v1/recurring-series/s1').flush(series({ canChange }));
    await settle();
    return { http, host: fixture.nativeElement as HTMLElement };
  }

  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('offers to change the series or delete occurrences to those who may', async () => {
    const { host } = await open({ detached: false }, true);
    expect(text(host.querySelector('a.series-badge'))).toBe('event_repeat Occurrence of “Weekly on-call duty” · Dec 14, 2026');
    const menu = host.querySelector('button.series-menu');
    expect(menu?.getAttribute('aria-label')).toBe('Actions on the recurring series');
    (menu as HTMLElement).click();
    await settle();
    expect(Array.from(document.querySelectorAll('.mat-mdc-menu-panel button')).map((b) => text(b))).toEqual([
      'edit_calendarChange the series…',
      'event_busyDelete occurrences…',
    ]);
    expect(await axeViolations(host)).toEqual([]);
  });

  it('tells a late occurrence, or one closed as not done (L11-US05)', async () => {
    const late = await open({ detached: false, late: true, notDone: false } as { detached: boolean }, false);
    expect(text(late.host.querySelector('ui-status-chip'))).toBe('Status: Late');
    expect(await axeViolations(late.host)).toEqual([]);
    TestBed.resetTestingModule();
    const closed = await open({ detached: false, late: false, notDone: true } as { detached: boolean }, false);
    expect(text(closed.host.querySelector('ui-status-chip'))).toBe('Status: Not done');
  });

  it('offers nothing to the others, and tells a detached occurrence', async () => {
    const { host } = await open({ detached: false }, false);
    expect(host.querySelector('button.series-menu')).toBeNull();
    TestBed.resetTestingModule();
    const detached = await open({ detached: true }, true);
    expect(text(detached.host.querySelector('a.series-badge'))).toBe('event_repeat Detached from “Weekly on-call duty” · Dec 14, 2026');
    expect(detached.host.querySelector('button.series-menu')).toBeNull();
  });
});
