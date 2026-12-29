import { TestBed } from '@angular/core/testing';

import { LocaleService } from '../i18n/locale.service';
import { provideI18nTesting } from '../testing/i18n-testing';
import { PROJECT_SOURCE_URL, SourceLink } from './source-link';

describe('SourceLink', () => {
  it('links to the published source code, in the language of the user', async () => {
    TestBed.configureTestingModule({ providers: [provideI18nTesting()] });
    const fixture = TestBed.createComponent(SourceLink);
    await fixture.whenStable();
    const link = (fixture.nativeElement as HTMLElement).querySelector('a')!;
    expect(link.getAttribute('href')).toBe(PROJECT_SOURCE_URL);
    expect(link.textContent).toBe('Source code');

    TestBed.inject(LocaleService).use('fr');
    await fixture.whenStable();
    expect(link.textContent).toBe('Code source');
  });
});
