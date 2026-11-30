/**
 * Tests of the segmented progress bar (L09-US07): the share done rounded
 * down, a segment per category with tickets as wide as its count, a
 * progress bar for screen readers with the counts as its text, the
 * optional legend; accessibility.
 */
import { Component, signal } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { SegmentedProgress, donePercentOf } from './segmented-progress';

describe('donePercentOf', () => {
  it('rounds down, so that a hundred means all done', () => {
    expect(donePercentOf(3, 3, 4)).toBe(40);
    expect(donePercentOf(1, 0, 2)).toBe(66);
    expect(donePercentOf(0, 0, 5)).toBe(100);
    expect(donePercentOf(0, 0, 0)).toBe(0);
  });
});

@Component({
  imports: [SegmentedProgress],
  template: `<ui-segmented-progress [todo]="todo()" [inProgress]="3" [done]="4" label="Progress of Unified authentication" [legend]="legend()" />`,
})
class Host {
  readonly todo = signal(3);
  readonly legend = signal(false);
}

describe('SegmentedProgress', () => {
  async function render(change?: (host: Host) => void) {
    TestBed.configureTestingModule({ providers: [provideI18nTesting()] });
    const fixture = TestBed.createComponent(Host);
    change?.(fixture.componentInstance);
    fixture.detectChanges();
    await fixture.whenStable();
    return fixture.nativeElement as HTMLElement;
  }

  it('is a progress bar with a segment per category, the counts as its text', async () => {
    const host = await render();
    const bar = host.querySelector('[role="progressbar"]')!;
    expect(bar.getAttribute('aria-valuenow')).toBe('40');
    expect(bar.getAttribute('aria-label')).toBe('Progress of Unified authentication');
    expect(bar.getAttribute('aria-valuetext')).toBe('40% done: 4 done, 3 in progress, 3 to do, of 10 tickets');
    const segments = Array.from(host.querySelectorAll<HTMLElement>('.segment'));
    expect(segments.map((s) => [s.dataset['category'], s.style.flexGrow])).toEqual([
      ['done', '4'],
      ['progress', '3'],
      ['todo', '3'],
    ]);
    expect(host.querySelector('.legend')).toBeNull();
    expect(await axeViolations(host)).toEqual([]);
  });

  it('leaves out empty categories and says the counts in a legend', async () => {
    const host = await render((h) => {
      h.todo.set(0);
      h.legend.set(true);
    });
    expect(Array.from(host.querySelectorAll<HTMLElement>('.segment')).map((s) => s.dataset['category'])).toEqual(['done', 'progress']);
    expect(Array.from(host.querySelectorAll('.legend .key')).map((k) => k.textContent?.trim())).toEqual(['4 done', '3 in progress', '0 to do']);
    expect(await axeViolations(host)).toEqual([]);
  });
});
