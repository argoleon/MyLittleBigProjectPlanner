/**
 * Tests of the burndown chart (L09-US04): the scale and lines from the
 * start value and each day's end, days to come left out of the remaining
 * line, the marks and ticks; the chart as one named image, its table view
 * with the same values; accessibility.
 */
import { Component, signal } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { axeViolations } from 'ui/testing';

import { BURNDOWN_FRAME, BurndownChart, BurndownLabels, BurndownPoint, burndownGeometry } from './burndown-chart';

const DAYS: BurndownPoint[] = [
  { date: '2026-11-09', ideal: 30, remaining: 40, working: true },
  { date: '2026-11-10', ideal: 20, remaining: 20, working: true },
  { date: '2026-11-11', ideal: 20, remaining: null, working: false },
  { date: '2026-11-12', ideal: 0, remaining: null, working: true },
];

describe('burndown geometry', () => {
  it('scales from zero to the highest value, the start first then each day', () => {
    const frame = { width: 100, height: 100, left: 0, right: 0, top: 0, bottom: 0 };
    const g = burndownGeometry(40, DAYS, frame);
    // Five points across: the start, then four days.
    expect(g.ideal).toBe('M0,0 L25,25 L50,50 L75,50 L100,100');
    // Days to come are not drawn.
    expect(g.remaining).toBe('M0,0 L25,0 L50,50');
    expect(g.last).toEqual({ x: 50, y: 50 });
    expect(g.ticks).toEqual([
      { y: 100, value: 0 },
      { y: 50, value: 20 },
      { y: 0, value: 40 },
    ]);
    expect(g.marks.map((m) => m.index)).toEqual([0, 2, 3]);
  });

  it('draws nothing remaining before the first day ends, and keeps a scale at zero', () => {
    const g = burndownGeometry(0, [{ date: '2026-11-09', ideal: 0, remaining: null, working: true }]);
    expect(g.remaining).toBe('');
    expect(g.last).toBeNull();
    expect(g.ticks.map((t) => t.value)).toEqual([0, 0.5, 1]);
    expect(burndownGeometry(5, []).marks).toEqual([]);
    expect(burndownGeometry(5, []).ideal).toBe(`M${BURNDOWN_FRAME.left},${BURNDOWN_FRAME.top}`);
  });
});

const LABELS: BurndownLabels = {
  summary: '20 points left on 10 Nov., at the ideal line',
  remaining: 'Remaining',
  ideal: 'Ideal',
  date: 'Day',
  caption: 'Burndown of Sprint 24',
};

@Component({
  imports: [BurndownChart],
  template: `<ui-burndown-chart [start]="40" [days]="days" [labels]="labels" [format]="format" [view]="view()" />`,
})
class Host {
  readonly days = DAYS;
  readonly labels = LABELS;
  readonly format = (value: number) => `${value} pts`;
  readonly view = signal<'chart' | 'table'>('chart');
}

describe('BurndownChart', () => {
  async function render() {
    const fixture = TestBed.createComponent(Host);
    fixture.detectChanges();
    await fixture.whenStable();
    return fixture;
  }

  it('is one named image with its legend', async () => {
    const fixture = await render();
    const host = fixture.nativeElement as HTMLElement;
    const svg = host.querySelector('svg')!;
    expect(svg.getAttribute('role')).toBe('img');
    expect(svg.getAttribute('aria-label')).toBe(LABELS.summary);
    expect(svg.querySelector('.remaining')?.getAttribute('d')).toContain('L');
    expect(Array.from(svg.querySelectorAll('.tick')).map((t) => t.textContent?.trim())).toEqual([
      '0 pts',
      '20 pts',
      '40 pts',
      '2026-11-09',
      '2026-11-11',
      '2026-11-12',
    ]);
    expect(Array.from(host.querySelectorAll('.legend .key')).map((k) => k.textContent?.trim())).toEqual(['Remaining', 'Ideal']);
    expect(await axeViolations(host)).toEqual([]);
  });

  it('shows the same values as a table', async () => {
    const fixture = await render();
    fixture.componentInstance.view.set('table');
    fixture.detectChanges();
    await fixture.whenStable();
    const host = fixture.nativeElement as HTMLElement;
    expect(host.querySelector('svg')).toBeNull();
    expect(host.querySelector('caption')?.textContent).toBe('Burndown of Sprint 24');
    const rows = Array.from(host.querySelectorAll('tbody tr')).map((r) =>
      Array.from(r.querySelectorAll('th, td')).map((c) => c.textContent?.trim()),
    );
    expect(rows).toEqual([
      ['2026-11-09', '40 pts', '30 pts'],
      ['2026-11-10', '20 pts', '20 pts'],
      ['2026-11-11', '–', '20 pts'],
      ['2026-11-12', '–', '0 pts'],
    ]);
    expect(host.querySelectorAll('tbody tr.off').length).toBe(1);
    expect(await axeViolations(host)).toEqual([]);
  });
});
