/**
 * Tests of the "Export" tab of the administration (L18-US01), the API
 * mocked at the HTTP level and the real translations: no export yet, one
 * asked for and followed until its archive can be downloaded, a refusal, a
 * failed one, one of the platform; accessibility.
 */
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { TenantExport, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { ExportTab, TENANT_EXPORT_POLL_MS } from './export-tab';

const URL = '/api/v1/tenant/exports';
const QUEUED: TenantExport = {
  id: 'e1',
  status: 'queued',
  byPlatform: false,
  requestedBy: 'Léa Moreau',
  sizeBytes: null,
  rows: null,
  files: null,
  downloadPath: null,
  createdAt: '2027-01-05T09:30:00Z',
  completedAt: null,
  expiresAt: null,
};
const READY: TenantExport = {
  ...QUEUED,
  status: 'ready',
  sizeBytes: 5_000_000,
  rows: 1200,
  files: 34,
  downloadPath: `${URL}/e1/file`,
  completedAt: '2027-01-05T09:31:00Z',
  expiresAt: '2027-01-12T09:31:00Z',
};

describe('ExportTab', () => {
  let poll: () => void;

  function setup() {
    TestBed.configureTestingModule({
      providers: [provideApi(), provideHttpClientTesting(), provideI18nTesting(), provideMaterialDefaults()],
    });
    const http = TestBed.inject(HttpTestingController);
    const settle = async () => {
      for (let i = 0; i < 3; i++) {
        await new Promise((resolve) => setTimeout(resolve, 10));
        TestBed.tick();
      }
    };
    const reply = async (method: 'GET' | 'POST', body: object, status = 200) => {
      await settle();
      http.expectOne((r) => r.method === method && r.url === URL).flush(body, { status, statusText: status < 400 ? 'OK' : 'Error' });
      await settle();
    };
    const real = globalThis.setInterval;
    vi.spyOn(globalThis, 'setInterval').mockImplementation(((run: () => void, ms?: number) => {
      if (ms !== TENANT_EXPORT_POLL_MS) return real(run, ms);
      poll = run;
      return 0;
    }) as typeof setInterval);
    const fixture = TestBed.createComponent(ExportTab);
    const host = fixture.nativeElement as HTMLElement;
    const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim() ?? '';
    const button = () => host.querySelector<HTMLButtonElement>('button')!;
    const cells = () => Array.from(host.querySelectorAll('td')).map(text);
    return { http, reply, settle, host, text, button, cells };
  }

  afterEach(() => {
    vi.restoreAllMocks();
    TestBed.inject(HttpTestingController).verify();
  });

  it('asks for an export and follows it until its archive can be downloaded', async () => {
    const { http, reply, settle, host, text, button, cells } = setup();
    await reply('GET', { items: [] });
    expect(text(host.querySelector('ui-empty-state'))).toContain('No export');
    // Nothing under way: nothing read again.
    poll();
    await settle();
    http.expectNone(URL);

    button().click();
    await reply('POST', QUEUED, 202);
    await reply('GET', { items: [QUEUED] });
    expect(button().disabled).toBe(true);
    expect(text(host.querySelector('[role=status]'))).toContain('being prepared');
    expect(cells()[0]).toContain('Léa Moreau');
    expect(cells()[1]).toBe('Waiting');
    expect(host.querySelector('a')).toBeNull();

    poll();
    await reply('GET', { items: [READY] });
    expect(button().disabled).toBe(false);
    expect(cells()[1]).toBe('Ready');
    expect(cells()[2]).toMatch(/MB 1,200 rows, 34 files$/);
    expect(cells()[3]).toContain('Jan 12, 2027');
    expect(host.querySelector('a')?.getAttribute('href')).toBe(`${URL}/e1/file`);
    expect(await axeViolations(host)).toEqual([]);
  });

  it('says why an export is refused, and shows the one of another admin', async () => {
    const { reply, host, text, button } = setup();
    await reply('GET', { items: [] });
    button().click();
    await reply('POST', { type: 'about:blank', title: 'Conflict', status: 409, code: 'tenant_export.in_progress' }, 409);
    await reply('GET', { items: [{ ...QUEUED, status: 'running' }] });
    expect(text(host.querySelector('[role=alert]'))).toBe('An export of the organization is already under way.');
    expect(button().disabled).toBe(true);
  });

  it('shows a failed export, and those of the platform or of a former member', async () => {
    const { reply, button, cells } = setup();
    await reply('GET', {
      items: [
        { ...QUEUED, status: 'failed', completedAt: READY.completedAt, expiresAt: READY.expiresAt, requestedBy: null },
        { ...READY, id: 'e2', byPlatform: true, requestedBy: null },
      ],
    });
    expect(button().disabled).toBe(false);
    expect(cells()[0]).toContain('A former member');
    expect(cells().slice(1, 5)).toEqual(['Failed', '–', '–', '–']);
    expect(cells()[5]).toContain('Platform administrator');
  });
});
