/**
 * Tests of the velocity chart (L09-US05): the scale from zero to the
 * highest value, the average included; two bars per comparable sprint and
 * none for the others; labels shortened to their slot; the chart as one
 * named image, its table view with the same values, the notes and the
 * average; accessibility.
 */
import { Component, signal } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { axeViolations } from 'ui/testing';

import { VelocityBar, VelocityChart, VelocityLabels, velocityGeometry } from './velocity-chart';

const FRAME = { width: 100, height: 100, left: 0, right: 0, top: 0, bottom: 0 };

describe('velocity geometry', () => {
  it('draws committed and completed side by side, scaled to the highest value', () => {
    const g = velocityGeometry(
      [
        { id: 's1', label: 'Sprint 1', committed: 30, completed: 20 },
        { id: 's2', label: 'S2', committed: null, completed: null },
      ],
      20,
      FRAME,
    );
    // Two slots of 50: bars of 15, 2.5 apart around the middle.
    expect(g.groups[0].committed).toEqual({ x: 8.75, y: 0, width: 15, height: 100 });
    expect(g.groups[0].completed).toEqual({ x: 26.25, y: 33.33, width: 15, height: 66.67 });
    expect(g.groups[0].x).toBe(25);
    // Seven characters fit in a slot of 50.
    expect(g.groups[0].label).toBe('Sprint…');
    expect(g.groups[1]).toEqual({ committed: null, completed: null, x: 75, label: 'S2' });
    expect(g.average).toBe(33.33);
    expect(g.ticks).toEqual([
      { y: 100, value: 0 },
      { y: 50, value: 15 },
      { y: 0, value: 30 },
    ]);
  });

  it('keeps the average in the scale, and a scale with nothing to draw', () => {
    const g = velocityGeometry([{ id: 's1', label: 'S1', committed: 4, completed: 2 }], 8, FRAME);
    expect(g.average).toBe(0);
    expect(g.groups[0].committed?.height).toBe(50);
    const empty = velocityGeometry([], null, FRAME);
    expect(empty.groups).toEqual([]);
    expect(empty.average).toBeNull();
    expect(empty.ticks.map((t) => t.value)).toEqual([0, 0.5, 1]);
  });

  it('caps the bars on few sprints', () => {
    const g = velocityGeometry([{ id: 's1', label: 'S1', committed: 1, completed: 1 }], 1);
    expect(g.groups[0].committed?.width).toBe(40);
  });
});

const BARS: VelocityBar[] = [
  { id: 's1', label: 'Sprint 1', committed: null, completed: null, note: 'Estimated in hours' },
  { id: 's2', label: 'Sprint 2', committed: 34, completed: 31 },
  { id: 's3', label: 'Sprint 3', committed: 30, completed: 0 },
];

const LABELS: VelocityLabels = {
  summary: 'Average: 15.5 pts completed per sprint',
  sprint: 'Sprint',
  committed: 'Committed',
  completed: 'Completed',
  average: 'Average',
  caption: 'Velocity of the last 3 sprints',
};

@Component({
  imports: [VelocityChart],
  template: `<ui-velocity-chart [bars]="bars" [average]="average()" [labels]="labels" [format]="format" [view]="view()" />`,
})
class Host {
  readonly bars = BARS;
  readonly labels = LABELS;
  readonly format = (value: number) => `${value} pts`;
  readonly average = signal<number | null>(15.5);
  readonly view = signal<'chart' | 'table'>('chart');
}

describe('VelocityChart', () => {
  async function render(change?: (host: Host) => void) {
    const fixture = TestBed.createComponent(Host);
    change?.(fixture.componentInstance);
    fixture.detectChanges();
    await fixture.whenStable();
    return { fixture, host: fixture.nativeElement as HTMLElement };
  }

  it('is one named image, with bars for comparable sprints and the average line', async () => {
    const { host } = await render();
    const svg = host.querySelector('svg')!;
    expect(svg.getAttribute('role')).toBe('img');
    expect(svg.getAttribute('aria-label')).toBe(LABELS.summary);
    expect(svg.querySelectorAll('.committed').length).toBe(2);
    expect(svg.querySelectorAll('.completed').length).toBe(2);
    expect(svg.querySelector('.average')).not.toBeNull();
    expect(Array.from(svg.querySelectorAll('.tick')).map((t) => t.textContent?.trim())).toEqual([
      '0 pts',
      '17 pts',
      '34 pts',
      'Sprint 1',
      'Sprint 2',
      'Sprint 3',
    ]);
    expect(Array.from(host.querySelectorAll('.legend .key')).map((k) => k.textContent?.trim())).toEqual(['Committed', 'Completed', 'Average']);
    expect(await axeViolations(host)).toEqual([]);
  });

  it('has no average line nor key without an average', async () => {
    const { host } = await render((h) => h.average.set(null));
    expect(host.querySelector('svg .average')).toBeNull();
    expect(Array.from(host.querySelectorAll('.legend .key')).map((k) => k.textContent?.trim())).toEqual(['Committed', 'Completed']);
  });

  it('shows the same values as a table, with the notes and the average', async () => {
    const { host } = await render((h) => h.view.set('table'));
    expect(host.querySelector('svg')).toBeNull();
    expect(host.querySelector('caption')?.textContent).toBe('Velocity of the last 3 sprints');
    const rows = Array.from(host.querySelectorAll('tbody tr, tfoot tr')).map((r) =>
      Array.from(r.querySelectorAll('th, td')).map((c) => c.textContent?.trim()),
    );
    expect(rows).toEqual([
      ['Sprint 1', 'Estimated in hours'],
      ['Sprint 2', '34 pts', '31 pts'],
      ['Sprint 3', '30 pts', '0 pts'],
      ['Average', '', '15.5 pts'],
    ]);
    expect(await axeViolations(host)).toEqual([]);
  });

  it('shows an average of zero', async () => {
    const { host } = await render((h) => {
      h.view.set('table');
      h.average.set(0);
    });
    expect(host.querySelector('tfoot td:last-child')?.textContent?.trim()).toBe('0 pts');
  });
});
