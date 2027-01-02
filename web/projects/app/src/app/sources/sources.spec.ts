/**
 * Tests of the external sources (P02-US05), the API mocked at the HTTP level
 * and the real translations: the tab (states, reading now, sending a file,
 * deleting), the dialog (connection test, creation, file refused, secret
 * kept or forgotten), then the values of a source in the form of a ticket
 * and in a configuration, searched on the server; accessibility of each.
 */
import { Type } from '@angular/core';
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { FormControl } from '@angular/forms';
import { MatDialog } from '@angular/material/dialog';
import { provideRouter } from '@angular/router';
import { ApiProblem, ConfigField, ExternalSource, FieldRaw, IssueFormField, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { conditionTexts } from '../configuration/conditions';
import { SourceNames } from '../configuration/source-names';
import { SourceValuesField } from '../configuration/source-values-field';
import { FieldInput } from '../issues/field-input';
import { SOURCES_POLL_MS, csvText, readingErrorKey, sourceReasonKey } from './sources';
import { SourcesTab } from './sources-tab';

const SOURCES = '/api/v1/external-sources';

const CUSTOMERS: ExternalSource = {
  id: 's1',
  name: 'Customers',
  kind: 'json',
  url: 'https://erp.example/customers',
  itemsPath: 'data.items',
  keyField: 'id',
  labelField: 'name',
  frequency: 'daily',
  hasAuthorization: true,
  pending: false,
  syncedAt: '2027-01-05T09:00:00Z',
  skippedCount: 0,
  valueCount: 1280,
  obsoleteCount: 3,
  version: 4,
};

const SITES: ExternalSource = {
  id: 's2',
  name: 'Sites',
  kind: 'csv',
  itemsPath: '',
  keyField: 'code',
  labelField: 'city',
  hasAuthorization: false,
  pending: false,
  syncedAt: null,
  skippedCount: 0,
  valueCount: 0,
  obsoleteCount: 0,
  version: 1,
};

const refused = (status: number, code: string, errors: { field: string; code: string }[] = []) => ({
  type: 'about:blank',
  title: 'Refused',
  status,
  code,
  errors,
});

function setup() {
  let poll: () => void = () => undefined;
  const every = globalThis.setInterval;
  vi.spyOn(globalThis, 'setInterval').mockImplementation(((run: () => void, ms?: number) => {
    if (ms !== SOURCES_POLL_MS) return every(run, ms);
    poll = run;
    return 0;
  }) as typeof setInterval);
  TestBed.configureTestingModule({
    providers: [provideRouter([]), provideApi(), provideHttpClientTesting(), provideI18nTesting(), provideMaterialDefaults()],
  });
  const http = TestBed.inject(HttpTestingController);
  const settle = async (ms = 10) => {
    for (let i = 0; i < 4; i++) {
      await new Promise((resolve) => setTimeout(resolve, ms));
      TestBed.tick();
    }
  };
  const answer = async (method: string, url: string, body: object | null, status = 200) => {
    let request: TestRequest | undefined;
    for (let i = 0; i < 50 && !request; i++) {
      [request] = http.match((r) => r.method === method && r.url === url);
      if (!request) await settle(5);
    }
    if (!request) throw new Error(`no ${method} ${url}`);
    request.flush(body, { status, statusText: status < 400 ? 'OK' : 'Error' });
    await settle();
    return request.request;
  };
  const show = async <T>(component: Type<T>, inputs: Record<string, unknown> = {}) => {
    const fixture = TestBed.createComponent(component);
    for (const [name, value] of Object.entries(inputs)) fixture.componentRef.setInput(name, value);
    document.body.appendChild(fixture.nativeElement);
    await settle();
    return { host: fixture.nativeElement as HTMLElement, fixture };
  };
  const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim() ?? '';
  const texts = (host: Element, selector: string) => Array.from(host.querySelectorAll(selector)).map(text);
  const click = async (element: Element | null | undefined) => {
    (element as HTMLElement).click();
    await settle();
  };
  const type = async (input: Element | null | undefined, value: string) => {
    const field = input as HTMLInputElement;
    field.dispatchEvent(new Event('focusin'));
    field.dispatchEvent(new Event('focus'));
    field.value = value;
    field.dispatchEvent(new Event('input'));
    await settle();
  };
  const choose = async (input: Element | null | undefined, content: BlobPart, name = 'sites.csv') => {
    Object.defineProperty(input, 'files', { value: [new File([content], name)], configurable: true });
    input!.dispatchEvent(new Event('change'));
    await settle();
  };
  const option = (label: string) => Array.from(document.querySelectorAll('mat-option')).find((o) => text(o) === label);
  const dialog = () => document.querySelector<HTMLElement>('mat-dialog-container')!;
  const control = (name: string) => dialog().querySelector(`[formcontrolname="${name}"]`);
  const chips = (host: Element) => texts(host, 'mat-chip-row').map((chip) => chip.replace('cancel', '').trim());
  const openTab = async (items: ExternalSource[]) => {
    const { host } = await show(SourcesTab);
    await answer('GET', SOURCES, { items });
    return host;
  };
  return { settle, answer, show, text, texts, click, type, choose, option, dialog, control, chips, openTab, poll: () => poll() };
}

afterEach(() => {
  TestBed.inject(MatDialog, null, { optional: true })?.closeAll();
  vi.restoreAllMocks();
  document.body.innerHTML = '';
  try {
    TestBed.inject(HttpTestingController, null, { optional: true })?.verify({ ignoreCancelled: true });
  } finally {
    TestBed.resetTestingModule();
  }
});

describe('what a source gives', () => {
  it('has a text for every reason, even one it does not know', () => {
    expect([sourceReasonKey('no_key'), sourceReasonKey('new_code')]).toEqual(['sources.reason.no_key', 'sources.reason.unknown']);
    const problem = (code: 'external_source.unreadable' | 'validation_failed', field: string) =>
      new ApiProblem(502, code, 'Refused', null, [{ field, code: 'busy' }]);
    expect(readingErrorKey(problem('external_source.unreadable', 'url'))).toBe('sources.reason.busy');
    expect(readingErrorKey(problem('validation_failed', 'content'))).toBe('sources.reason.busy');
    // The address is not well written: an error of the form.
    expect(readingErrorKey(problem('validation_failed', 'url'))).toBeNull();
  });

  it('reads a file in UTF-8, or as spreadsheets write it on Windows', async () => {
    expect(await csvText(new Blob(['code;ville\n1;Orléans']))).toBe('code;ville\n1;Orléans');
    expect(await csvText(new Blob([new Uint8Array([0x4f, 0x72, 0x6c, 0xe9, 0x61, 0x6e, 0x73])]))).toBe('Orléans');
  });
});

describe('SourcesTab', () => {
  it('lists the sources with how their last reading went, and follows the one being read', async () => {
    const { openTab, text, texts, answer, poll } = setup();
    const failing = { ...CUSTOMERS, failure: 'unauthorized', failingSince: '2027-01-06T09:00:00Z' };
    const host = await openTab([failing, SITES]);
    const rows = Array.from(host.querySelectorAll('tr[mat-row]'));
    expect(text(rows[0].querySelector('.mat-column-name'))).toBe('Customershttps://erp.example/customers');
    expect(text(rows[0].querySelector('.mat-column-values'))).toBe('1,280 Obsolete: 3');
    const state = text(rows[0].querySelector('.state'));
    expect(state).toContain('Failing since Jan 6, 2027');
    expect(state).toContain('The source refuses access: check the authorization.');
    expect(state).toContain('Read on Jan 5, 2027');
    expect(state).toContain('Every day');
    expect(texts(rows[1], '.state span')).toEqual(['Waiting for its file']);
    expect(rows[1].querySelector('button.sync')).toBeNull();
    expect(rows[0].querySelector('button.send')).toBeNull();
    expect(await axeViolations(host)).toEqual([]);
    // Nothing is being read: not asked again.
    poll();
    await answer('GET', SOURCES, { items: [] }).then(
      () => expect.unreachable(),
      (error: Error) => expect(error.message).toContain('no GET'),
    );
  });

  it('reads an address now, and looks again until it is done', async () => {
    const { openTab, text, click, answer, poll } = setup();
    const host = await openTab([CUSTOMERS]);
    await click(host.querySelector('button.sync'));
    await answer('POST', `${SOURCES}/s1/sync`, { ...CUSTOMERS, pending: true }, 202);
    await answer('GET', SOURCES, { items: [{ ...CUSTOMERS, pending: true }] });
    expect(text(host.querySelector('[role="status"]'))).toBe('“Customers” will be read within seconds.');
    expect(text(host.querySelector('.state'))).toContain('Being read…');
    expect(host.querySelector<HTMLButtonElement>('button.sync')?.disabled).toBe(true);
    poll();
    await answer('GET', SOURCES, { items: [CUSTOMERS] });
    expect(text(host.querySelector('.state'))).not.toContain('Being read…');
  });

  it('sends the file of a CSV source, and says why one is refused', async () => {
    const { openTab, text, choose, answer } = setup();
    const host = await openTab([SITES]);
    const input = host.querySelector('input[type="file"]');
    await choose(input, 'x;y\n1;Paris');
    const sent = await answer('PUT', `${SOURCES}/s2/file`, refused(400, 'validation_failed', [{ field: 'content', code: 'no_key' }]), 400);
    expect(sent.body).toEqual({ content: 'x;y\n1;Paris' });
    await answer('GET', SOURCES, { items: [SITES] });
    expect(text(host.querySelector('[role="alert"]'))).toBe('No line has this key: check the name of the column or property.');

    // Too large: refused here, nothing is sent.
    await choose(host.querySelector('input[type="file"]'), new Uint8Array(1024 * 1024 + 1));
    expect(text(host.querySelector('[role="alert"]'))).toBe('The file is over 1 MB.');

    await choose(host.querySelector('input[type="file"]'), 'code;city\n1;Paris');
    await answer('PUT', `${SOURCES}/s2/file`, { ...SITES, valueCount: 1 });
    await answer('GET', SOURCES, { items: [{ ...SITES, valueCount: 1, syncedAt: '2027-01-05T09:00:00Z' }] });
    expect(text(host.querySelector('[role="status"]'))).toBe('The file of “Sites” is read: its values are up to date.');
  });

  it('deletes a source once confirmed, unless a field uses it', async () => {
    const { openTab, text, click, dialog, answer } = setup();
    const host = await openTab([CUSTOMERS]);
    await click(host.querySelector('button.delete'));
    await click(Array.from(dialog().querySelectorAll('button')).find((b) => text(b) === 'Delete'));
    const asked = await answer('DELETE', `${SOURCES}/s1`, refused(409, 'external_source.in_use'), 409);
    expect(asked.headers.get('If-Match')).toBe('"4"');
    await answer('GET', SOURCES, { items: [CUSTOMERS] });
    expect(text(host.querySelector('[role="alert"]'))).toContain('A field takes its values from this source');
  });

  it('says when there is none', async () => {
    const { openTab, text } = setup();
    expect(text((await openTab([])).querySelector('ui-empty-state'))).toContain('No source');
  });
});

describe('SourceDialog', () => {
  it('tests an address before it is saved, then adds it', async () => {
    const { openTab, text, texts, click, type, dialog, control, answer } = setup();
    const host = await openTab([]);
    await click(host.querySelector('button.add'));
    // What the test needs is missing: said, nothing is sent.
    await click(dialog().querySelector('button.try'));
    expect(texts(dialog(), 'mat-error')).toEqual(Array(3).fill('This field is required.'));
    expect(await axeViolations(dialog())).toEqual([]);

    await type(control('url'), 'https://erp.example/customers');
    await type(control('itemsPath'), 'data.items');
    await type(control('keyField'), 'id');
    await type(control('labelField'), 'name');
    await type(control('authorization'), 'Bearer one');
    await click(dialog().querySelector('button.try'));
    const reading = {
      kind: 'json',
      url: 'https://erp.example/customers',
      itemsPath: 'data.items',
      keyField: 'id',
      labelField: 'name',
      authorization: 'Bearer one',
    };
    const tried = await answer('POST', `${SOURCES}/test`, refused(502, 'external_source.unreadable', [{ field: 'url', code: 'unavailable' }]), 502);
    expect(tried.body).toEqual(reading);
    expect(text(dialog().querySelector('.reading'))).toBe('The source does not answer: check the address, or try again later.');

    await click(dialog().querySelector('button.try'));
    await answer('POST', `${SOURCES}/test`, { count: 1280, skipped: 2, values: [{ key: 'C-1', label: 'Acme' }] });
    expect(dialog().querySelector('.reading')).toBeNull();
    expect(text(dialog().querySelector('.count'))).toBe('Values read: 1,280');
    expect(texts(dialog(), '.sample li')).toEqual(['C-1 Acme']);
    expect(await axeViolations(dialog())).toEqual([]);

    // Typing makes the test one of something else.
    await type(control('name'), 'Customers');
    expect(dialog().querySelector('.count')).toBeNull();
    await click(dialog().querySelector('button.save'));
    const created = await answer('POST', SOURCES, refused(409, 'external_source.name_taken', [{ field: 'name', code: 'taken' }]), 409);
    expect(created.body).toEqual({ name: 'Customers', ...reading, frequency: 'daily' });
    expect(created.headers.get('Idempotency-Key')).toBeTruthy();
    expect(texts(dialog(), 'mat-error')).toEqual(['This value is already used.']);
    await type(control('name'), 'Clients');
    await click(dialog().querySelector('button.save'));
    await answer('POST', SOURCES, { ...CUSTOMERS, name: 'Clients' }, 201);
    await answer('GET', SOURCES, { items: [CUSTOMERS] });
    expect(text(host.querySelector('[role="status"]'))).toBe('“Clients” is saved.');
  });

  it('keeps the source added when its file is refused, and changes it the next time', async () => {
    const { openTab, text, click, type, choose, option, dialog, control, answer } = setup();
    const host = await openTab([]);
    await click(host.querySelector('button.add'));
    await click(control('kind')?.querySelector('.mat-mdc-select-trigger'));
    await click(option('CSV file'));
    expect(control('url')).toBeNull();
    await type(control('name'), 'Sites');
    await type(control('keyField'), 'code');
    await type(control('labelField'), 'town');
    await click(dialog().querySelector('button.try'));
    expect(text(dialog().querySelector('.reading'))).toBe('Choose a file.');
    await choose(dialog().querySelector('input[type="file"]'), 'code;city\n1;Paris');
    expect(text(dialog().querySelector('.file-name'))).toBe('sites.csv');

    await click(dialog().querySelector('button.save'));
    const created = await answer('POST', SOURCES, { ...SITES, labelField: 'town' }, 201);
    expect(created.body).toEqual({ name: 'Sites', kind: 'csv', keyField: 'code', labelField: 'town' });
    await answer('PUT', `${SOURCES}/s2/file`, refused(400, 'validation_failed', [{ field: 'content', code: 'no_label' }]), 400);
    expect(text(dialog().querySelector('.reading'))).toBe('No line has this label: check the name of the column or property.');

    await type(control('labelField'), 'city');
    await click(dialog().querySelector('button.save'));
    const changed = await answer('PUT', `${SOURCES}/s2`, { ...SITES, version: 2 });
    expect(changed.headers.get('If-Match')).toBe('"1"');
    await answer('PUT', `${SOURCES}/s2/file`, { ...SITES, version: 2, valueCount: 1 });
    await answer('GET', SOURCES, { items: [SITES] });
    expect(text(host.querySelector('[role="status"]'))).toBe('“Sites” is saved.');
  });

  it('keeps the stored authorization unless another is given or it is forgotten', async () => {
    const { openTab, text, texts, click, type, dialog, control, answer } = setup();
    const host = await openTab([CUSTOMERS]);
    await click(host.querySelector('button.edit'));
    expect((control('authorization') as HTMLInputElement).value).toBe('');
    await click(dialog().querySelector('button.try'));
    const tried = await answer('POST', `${SOURCES}/test`, { count: 1, skipped: 0, values: [] });
    expect(tried.body.sourceId).toBe('s1');
    expect('authorization' in tried.body).toBe(false);

    await type(control('url'), 'https://crm.example/customers');
    await click(dialog().querySelector('button.save'));
    const moved = await answer('PUT', `${SOURCES}/s1`, refused(400, 'validation_failed', [{ field: 'authorization', code: 'required' }]), 400);
    expect('authorization' in moved.body).toBe(false);
    expect(texts(dialog(), 'mat-error')).toEqual(['This field is required.']);

    await click(dialog().querySelector('mat-slide-toggle button'));
    await type(control('authorization'), '');
    await click(dialog().querySelector('button.save'));
    const forgotten = await answer('PUT', `${SOURCES}/s1`, { ...CUSTOMERS, hasAuthorization: false });
    expect(forgotten.body.authorization).toBe('');
    await answer('GET', SOURCES, { items: [CUSTOMERS] });
    expect(text(host.querySelector('[role="status"]'))).toBe('“Customers” is saved.');
  });
});

describe('the values of a source on a ticket', () => {
  const CUSTOMER: IssueFormField = {
    fieldId: 'f1',
    key: 'customer',
    label: 'Customer',
    kind: 'single_select',
    mode: 'required',
    calculated: false,
    searchable: true,
    values: [
      { id: 'v1', label: 'Acme', children: [] },
      { id: 'v9', label: 'Old Corp', children: [], obsolete: true },
    ],
  };
  const SEARCH = '/api/v1/projects/PLAT/fields/f1/values';

  it('are searched on the server when the list is long, the one held shown as obsolete', async () => {
    const { show, type, click, option, chips, answer, text } = setup();
    const control = new FormControl<FieldRaw>('v9');
    const { host } = await show(FieldInput, { field: CUSTOMER, control, projectKey: 'PLAT' });
    expect(chips(host)).toEqual(['Old Corp (obsolete)']);
    // One at most: no search until it is removed.
    expect(host.querySelector('input')).toBeNull();
    expect(await axeViolations(host)).toEqual([]);
    await click(host.querySelector('[matchipremove]'));
    expect(control.value).toBeNull();

    // The first values as soon as the search is used, then those that match.
    await type(host.querySelector('input.value-search'), '');
    expect((await answer('GET', SEARCH, [])).params.has('search')).toBe(false);
    await type(host.querySelector('input.value-search'), 'glo');
    await new Promise((resolve) => setTimeout(resolve, 300));
    const asked = await answer('GET', SEARCH, [
      { id: 'v7', label: 'Globex', obsolete: false },
      { id: 'v8', label: 'Glorious', obsolete: true },
    ]);
    expect(asked.params.get('search')).toBe('glo');
    expect(option('Glorious')).toBeUndefined();
    await click(option('Globex'));
    expect(control.value).toBe('v7');
    expect(control.dirty).toBe(true);
    expect(chips(host)).toEqual(['Globex']);
    expect(text(host)).not.toContain('v7');
  });

  it('are added one by one to a list of several, and say when nothing matches or the search failed', async () => {
    const { show, type, click, option, chips, answer } = setup();
    const control = new FormControl<FieldRaw>(['v1']);
    const { host } = await show(FieldInput, { field: { ...CUSTOMER, kind: 'multi_select' }, control, projectKey: 'PLAT' });
    const input = () => host.querySelector('input.value-search');
    await type(input(), '');
    await answer('GET', SEARCH, [
      { id: 'v1', label: 'Acme', obsolete: false },
      { id: 'v7', label: 'Globex', obsolete: false },
    ]);
    expect(option('Acme')).toBeUndefined();
    await click(option('Globex'));
    expect(control.value).toEqual(['v1', 'v7']);
    expect(chips(host)).toEqual(['Acme', 'Globex']);

    await type(input(), 'zzz');
    await new Promise((resolve) => setTimeout(resolve, 300));
    await answer('GET', SEARCH, []);
    expect(option('No value matches.')).toBeDefined();
    await type(input(), 'zz');
    await new Promise((resolve) => setTimeout(resolve, 300));
    await answer('GET', SEARCH, refused(500, 'internal'), 500);
    expect(option('The search failed. Change the text to try again.')).toBeDefined();
    await click(host.querySelector('[matchipremove]'));
    expect(control.value).toEqual(['v7']);
  });

  it('are a plain list when short, the obsolete one marked', async () => {
    const { show, click, texts } = setup();
    const { host } = await show(FieldInput, {
      field: { ...CUSTOMER, searchable: undefined },
      control: new FormControl<FieldRaw>('v9'),
      projectKey: 'PLAT',
    });
    expect(texts(host, '.mat-mdc-select-value-text')).toEqual(['Old Corp (obsolete)']);
    await click(host.querySelector('.mat-mdc-select-trigger'));
    expect(texts(document.body, 'mat-option')).toEqual(['None', 'Acme', 'Old Corp (obsolete)']);
  });
});

describe('the values of a source in a configuration', () => {
  const VALUES = `${SOURCES}/s1/values`;

  it('show by name and are searched in the source', async () => {
    const { show, type, click, option, chips, answer } = setup();
    const { host, fixture } = await show(SourceValuesField, { sourceId: 's1', label: 'Value', value: ['v1', 'v2'], multiple: true });
    const changed = vi.fn();
    fixture.componentInstance.changed.subscribe(changed);
    const read = await answer('GET', VALUES, [{ id: 'v1', label: 'Acme', obsolete: true }]);
    expect(read.params.get('ids')).toBe('v1,v2');
    expect(chips(host)).toEqual(['Acme (obsolete)', 'Unnamed value']);

    await type(host.querySelector('input.value-search'), '');
    await answer('GET', VALUES, [{ id: 'v7', label: 'Globex', obsolete: false }]);
    await click(option('Globex'));
    expect(changed).toHaveBeenCalledWith(['v1', 'v2', 'v7']);
  });

  it('are named in the words of a condition, read together and once', async () => {
    const { answer, settle } = setup();
    const names = TestBed.inject(SourceNames);
    const field = { id: 'f1', kind: 'single_select', labelTranslations: { en: 'Customer' }, options: { sourceId: 's1' } } as unknown as ConfigField;
    const condition = (value: string) => ({ kind: 'field' as const, fieldId: 'f1', operator: 'equals' as const, value });
    const say = () =>
      conditionTexts({ group: { mode: 'all', conditions: [condition('v1'), condition('v2')] } } as never, null, {
        t: (_, params) => `${params?.['name']} = ${params?.['value']}`,
        label: (labels) => labels['en'] ?? '',
        fields: [field],
        role: () => undefined,
        sourceValue: (source, id) => names.nameOf(source, id),
      });
    expect(say()).toEqual(['Customer = …', 'Customer = …']);
    const read = await answer('GET', VALUES, [{ id: 'v1', label: 'Acme', obsolete: false }]);
    expect(read.params.get('ids')).toBe('v1,v2');
    await settle();
    expect(say()[0]).toBe('Customer = Acme');
    expect(names.nameOf('s1', 'v2')).toBe('');
  });
});
