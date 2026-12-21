import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { AccessibilityPage } from './accessibility-page';

describe('AccessibilityPage', () => {
  it('shows the statement in the frame of the pages before signing in, wide enough to read', async () => {
    localStorage.clear();
    TestBed.configureTestingModule({ providers: [provideI18nTesting(), provideRouter([])] });
    const fixture = TestBed.createComponent(AccessibilityPage);
    await fixture.whenStable();
    const element = fixture.nativeElement as HTMLElement;
    expect(element.querySelector('main.card.wide h1')?.textContent).toBe('Accessibility statement');
    expect(element.querySelector('header .brand-name')?.textContent).toBe('My Little Big Project Planner');
    expect(element.querySelector('footer a.accessibility')?.getAttribute('href')).toBe('/accessibility');
    expect(await axeViolations(element)).toEqual([]);
  });
});
