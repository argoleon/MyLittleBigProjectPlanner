/**
 * Tests of the remaining work in a ticket's details (L10-US02), with the API
 * mocked at the HTTP level and the real translations: shown as a duration,
 * re-estimated in place and saved, cancelled with Escape, refused before or
 * by the API, read only for those who may not re-estimate; accessibility.
 */
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { Issue, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { RemainingDetail } from './remaining-detail';

const ISSUE = { id: 'i1', key: 'PLAT-142', summary: 'Migrate to OIDC' } as unknown as Issue;

async function settle(): Promise<void> {
  for (let i = 0; i < 3; i++) {
    await new Promise((resolve) => setTimeout(resolve, 20));
    TestBed.tick();
  }
}

const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim();

describe('RemainingDetail', () => {
  async function open(remainingMinutes: number | null, canEstimate = true) {
    TestBed.configureTestingModule({ providers: [provideApi(), provideHttpClientTesting(), provideI18nTesting(), provideMaterialDefaults()] });
    const fixture = TestBed.createComponent(RemainingDetail);
    fixture.componentRef.setInput('issue', ISSUE);
    fixture.componentRef.setInput('remainingMinutes', remainingMinutes);
    fixture.componentRef.setInput('canEstimate', canEstimate);
    const saved: unknown[] = [];
    fixture.componentInstance.saved.subscribe(() => saved.push(true));
    await settle();
    const host = fixture.nativeElement as HTMLElement;
    const input = () => host.querySelector('input') as HTMLInputElement;
    const typeIn = async (value: string) => {
      input().value = value;
      input().dispatchEvent(new Event('input'));
      await settle();
    };
    return { http: TestBed.inject(HttpTestingController), host, saved, input, typeIn };
  }

  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('shows the remaining work and re-estimates it in place', async () => {
    const { http, host, saved, input, typeIn } = await open(3840);
    expect(text(host.querySelector('.value'))).toBe('64 h');
    expect(host.querySelector('button.edit')?.getAttribute('aria-label')).toBe('Re-estimate the remaining work');
    (host.querySelector('button.edit') as HTMLElement).click();
    await settle();
    expect(input().value).toBe('64h');
    expect(await axeViolations(host)).toEqual([]);
    await typeIn('61h');
    (host.querySelector('button.save') as HTMLElement).click();
    await settle();
    const request = http.expectOne('/api/v1/issues/i1/remaining');
    expect(request.request.method).toBe('PUT');
    expect(request.request.body).toEqual({ remaining: '61h' });
    request.flush({ remainingMinutes: 3660, version: 4 });
    await settle();
    expect(saved).toEqual([true]);
    expect(host.querySelector('input')).toBeNull();
  });

  it('clears it when emptied, and cancels with Escape', async () => {
    const { http, host, input, typeIn } = await open(600);
    (host.querySelector('button.edit') as HTMLElement).click();
    await settle();
    await typeIn('2h');
    input().dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    await settle();
    expect(host.querySelector('input')).toBeNull();
    expect(text(host.querySelector('.value'))).toBe('10 h');
    (host.querySelector('button.edit') as HTMLElement).click();
    await settle();
    await typeIn('');
    (host.querySelector('button.save') as HTMLElement).click();
    await settle();
    const request = http.expectOne('/api/v1/issues/i1/remaining');
    expect(request.request.body).toEqual({ remaining: '' });
    request.flush({ remainingMinutes: null, version: 5 });
    await settle();
  });

  it('refuses what it cannot read, and shows what the API refuses', async () => {
    const { http, host, typeIn } = await open(null);
    expect(text(host.querySelector('.value'))).toBe('—');
    (host.querySelector('button.edit') as HTMLElement).click();
    await settle();
    await typeIn('-3');
    (host.querySelector('button.save') as HTMLElement).click();
    await settle();
    expect(text(host.querySelector('[role="alert"]'))).toBe('Type a duration such as 1h30, 1.5 or 90m.');
    await typeIn('3h');
    (host.querySelector('button.save') as HTMLElement).click();
    await settle();
    http
      .expectOne('/api/v1/issues/i1/remaining')
      .flush(
        { code: 'node.archived', status: 409, title: 'Archived' },
        { status: 409, statusText: 'Conflict', headers: { 'content-type': 'application/problem+json' } },
      );
    await settle();
    expect(host.querySelector('[role="alert"]')).not.toBeNull();
    expect(host.querySelector('input')).not.toBeNull();
  });

  it('is read only for those who may not re-estimate', async () => {
    const { host } = await open(600, false);
    expect(text(host.querySelector('.value'))).toBe('10 h');
    expect(host.querySelector('button.edit')).toBeNull();
  });
});
