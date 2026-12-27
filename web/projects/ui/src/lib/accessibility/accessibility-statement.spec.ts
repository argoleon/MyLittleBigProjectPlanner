import { TestBed } from '@angular/core/testing';

import { LocaleService } from '../i18n/locale.service';
import { axeViolations } from '../testing/axe';
import { provideI18nTesting } from '../testing/i18n-testing';
import { AccessibilityStatement, DEFENSEUR_DES_DROITS_URL, PROJECT_ISSUES_URL } from './accessibility-statement';

async function render() {
  TestBed.configureTestingModule({ providers: [provideI18nTesting()] });
  const fixture = TestBed.createComponent(AccessibilityStatement);
  await fixture.whenStable();
  const element = fixture.nativeElement as HTMLElement;
  const texts = (selector: string) => Array.from(element.querySelectorAll(selector)).map((e) => e.textContent?.trim());
  return { fixture, element, texts };
}

beforeEach(() => localStorage.clear());

describe('AccessibilityStatement', () => {
  it('states the compliance, what is not accessible, how it was assessed and whom to tell', async () => {
    const { element, texts } = await render();
    expect(texts('h1')).toEqual(['Accessibility statement']);
    expect(texts('h2')).toEqual([
      'Compliance status',
      'Content that is not accessible',
      'How this statement was prepared',
      'Feedback and contact',
      'Remedies',
    ]);
    expect(element.querySelector('.compliance')?.textContent).toContain('74 of the 75 applicable criteria, that is 98.7%');
    expect(texts('.gaps li')).toHaveLength(2);
    expect(element.querySelector('a.project')?.getAttribute('href')).toBe(PROJECT_ISSUES_URL);
    expect(element.querySelector('a.remedies')?.getAttribute('href')).toBe(DEFENSEUR_DES_DROITS_URL);
    expect(await axeViolations(element)).toEqual([]);
  });

  it('is written in French too', async () => {
    const { fixture, element, texts } = await render();
    TestBed.inject(LocaleService).use('fr');
    await fixture.whenStable();
    expect(texts('h1')).toEqual(['Déclaration d’accessibilité']);
    expect(element.querySelector('.compliance')?.textContent).toContain('74 des 75 critères applicables, soit 98,7 %');
  });
});
