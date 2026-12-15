/**
 * Tests of the "Quotas" tab of the administration (L15-US06), the API
 * mocked at the HTTP level and the real translations: the rate limits of
 * the API and where the organization's comes from, the storage against its
 * quota or without one, the error state, accessibility.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { TenantQuotasView, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { QuotasTab } from './quotas-tab';

const QUOTAS: TenantQuotasView = {
  api: { tenantPerMinute: 6000, tenantSource: 'default', tokenPerMinute: 600, userPerMinute: 1200, addressPerMinute: 300 },
  storage: { quotaBytes: 10_000_000_000, usedBytes: 2_500_000_000 },
};

describe('QuotasTab', () => {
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
    const reply = async (body: object, status = 200): Promise<TestRequest> => {
      let request: TestRequest | undefined;
      for (let i = 0; i < 50 && !request; i++) {
        [request] = http.match((r) => r.url === '/api/v1/tenant/quotas');
        if (!request) await new Promise((resolve) => setTimeout(resolve, 20));
      }
      if (!request) throw new Error('no request of the quotas');
      request.flush(body, { status, statusText: status < 400 ? 'OK' : 'Error' });
      await settle();
      return request;
    };
    const fixture = TestBed.createComponent(QuotasTab);
    const host = fixture.nativeElement as HTMLElement;
    const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim();
    const limits = () => Array.from(host.querySelectorAll('.limit')).map((row) => [text(row.querySelector('dt')), text(row.querySelector('dd'))]);
    return { settle, reply, fixture, host, text, limits };
  }

  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('shows the rate limits in force and that the organization uses the default', async () => {
    const { settle, reply, host, limits, text } = setup();
    await settle();
    expect(host.querySelector('mat-progress-bar[mode="indeterminate"]')).not.toBeNull();
    const request = await reply(QUOTAS);
    expect(request.request.method).toBe('GET');
    expect(limits()).toEqual([
      ['All the API tokens and applications of the organization together Platform default', '6,000 per minute'],
      ['Each API token, service account token or application', '600 per minute'],
      ['Each person, in the web interface', '1,200 per minute'],
      ['Requests without sign-in, per network address', '300 per minute'],
    ]);
    expect(text(host.querySelector('#quotas-api'))).toBe('API requests');
    expect(text(host)).toContain('Quotas are set by the platform administrator');
  });

  it('tells when the organization has its own quota', async () => {
    const { settle, reply, limits } = setup();
    await settle();
    await reply({ ...QUOTAS, api: { ...QUOTAS.api, tenantPerMinute: 900, tenantSource: 'tenant' } } satisfies TenantQuotasView);
    expect(limits()[0]).toEqual(['All the API tokens and applications of the organization together Set for this organization', '900 per minute']);
  });

  it('shows the storage used against its quota', async () => {
    const { settle, reply, host, text } = setup();
    await settle();
    await reply(QUOTAS);
    expect(text(host.querySelector('.usage'))).toBe('2.5 GB used of 10 GB');
    const bar = host.querySelector('mat-progress-bar[mode="determinate"]');
    expect(bar?.getAttribute('aria-valuenow')).toBe('25');
    expect(bar?.getAttribute('aria-label')).toBe('Storage used: 25%');
  });

  it('shows the storage used without a quota', async () => {
    const { settle, reply, host, text } = setup();
    await settle();
    await reply({ ...QUOTAS, storage: { quotaBytes: null, usedBytes: 0 } } satisfies TenantQuotasView);
    expect(text(host.querySelector('.usage'))).toBe('0 bytes used · no limit');
    expect(host.querySelector('mat-progress-bar')).toBeNull();
  });

  it('offers to retry when the quotas cannot be read', async () => {
    const { settle, reply, host } = setup();
    await settle();
    await reply({ type: 'about:blank', title: 'Forbidden', status: 403, code: 'forbidden' }, 403);
    expect(host.querySelector('ui-error-state')).not.toBeNull();
    expect(host.querySelector('.limit')).toBeNull();
  });

  it('has no accessibility violation', async () => {
    const { settle, reply, host } = setup();
    await settle();
    await reply(QUOTAS);
    expect(await axeViolations(host)).toEqual([]);
  });
});
