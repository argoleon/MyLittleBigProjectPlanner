/**
 * Tests of the count chart (L14-US02): bars as long as their count against
 * the biggest; the ring's arcs from the top, clockwise, sharing the whole;
 * status colors for statuses, series colors in turn otherwise, a neutral one
 * for "Others"; the chart as one named image, its table view with the same
 * counts; accessibility.
 */
import { Component, signal } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { axeViolations } from 'ui/testing';

import { CountChart, CountChartLabels, CountSlice, countBars, pieArcs, sliceColor } from './count-chart';

const SLICES: CountSlice[] = [
  { key: 'todo', label: 'To do', count: 22, tone: 'todo' },
  { key: 'in_progress', label: 'In progress', count: 11, tone: 'progress' },
  { key: 'done', label: 'Done', count: 0, tone: 'done' },
  { key: 'others', label: 'Others', count: 11, others: true },
];

const LABELS: CountChartLabels = {
  summary: 'Tickets by status: To do 22, In progress 11, Done 0, Others 11',
  caption: 'Tickets by status',
  value: 'Status',
  count: 'Tickets',
};

describe('count chart geometry', () => {
  it('draws bars against the biggest count, colored by status or in series', () => {
    const bars = countBars(SLICES);
    expect(bars.map((b) => [b.percent, b.color])).toEqual([
      [100, 'var(--app-status-todo-bar)'],
      [50, 'var(--app-status-progress-bar)'],
      [0, 'var(--app-status-done-bar)'],
      [50, 'var(--app-chart-others)'],
    ]);
    const people = countBars([
      { key: 'a', label: 'Ana', count: 3 },
      { key: 'b', label: 'Ben', count: 1 },
      { key: 'o', label: 'Others', count: 2, others: true },
    ]);
    expect(people.map((b) => b.color)).toEqual(['var(--app-chart-1)', 'var(--app-chart-2)', 'var(--app-chart-others)']);
    expect(countBars([{ key: 'a', label: 'Ana', count: 0 }])[0].percent).toBe(0);
    // Series colors come round again after the eighth.
    expect(sliceColor({ key: 'x', label: 'x', count: 1 }, 8)).toBe('var(--app-chart-1)');
  });

  it('shares the ring from the top, clockwise, leaving out empty values', () => {
    const arcs = pieArcs(SLICES);
    expect(arcs.map((a) => [a.key, a.share])).toEqual([
      ['todo', 0.5],
      ['in_progress', 0.25],
      ['others', 0.25],
    ]);
    // Half the ring: from the top round to the bottom, the large arc flag unset.
    expect(arcs[0].path).toBe('M50,2 A48,48 0 0 1 50,98 L50,78 A28,28 0 0 0 50,22 Z');
    expect(arcs[2].color).toBe('var(--app-chart-others)');
    // One value: a whole ring, drawn just short of closing.
    const whole = pieArcs([{ key: 'a', label: 'Ana', count: 4 }]);
    expect(whole).toHaveLength(1);
    expect(whole[0].path).toContain(' 0 1 1 ');
    expect(pieArcs([{ key: 'a', label: 'Ana', count: 0 }])).toEqual([]);
  });
});

@Component({
  imports: [CountChart],
  template: `<ui-count-chart [slices]="slices" [type]="type()" [labels]="labels" [format]="format" [view]="view()" />`,
})
class Host {
  readonly slices = SLICES;
  readonly labels = LABELS;
  readonly format = (value: number) => `${value}`;
  readonly type = signal<'bar' | 'pie'>('bar');
  readonly view = signal<'chart' | 'table'>('chart');
}

describe('CountChart', () => {
  async function render(change?: (host: Host) => void) {
    const fixture = TestBed.createComponent(Host);
    change?.(fixture.componentInstance);
    fixture.detectChanges();
    await fixture.whenStable();
    return fixture.nativeElement as HTMLElement;
  }

  it('is one named image of bars with their labels and counts', async () => {
    const host = await render();
    const chart = host.querySelector('.chart')!;
    expect([chart.getAttribute('role'), chart.getAttribute('aria-label')]).toEqual(['img', LABELS.summary]);
    expect(Array.from(host.querySelectorAll('.bars .label')).map((l) => l.textContent)).toEqual(['To do', 'In progress', 'Done', 'Others']);
    expect(Array.from(host.querySelectorAll('.bars .count')).map((l) => l.textContent)).toEqual(['22', '11', '0', '11']);
    expect(Array.from(host.querySelectorAll('.fill')).map((r) => r.getAttribute('width'))).toEqual(['100', '50', '50']);
    expect(await axeViolations(host)).toEqual([]);
  });

  it('draws a ring and its legend', async () => {
    const host = await render((h) => h.type.set('pie'));
    expect(host.querySelectorAll('.ring .arc').length).toBe(3);
    expect(Array.from(host.querySelectorAll('.legend .label')).map((l) => l.textContent)).toEqual(['To do', 'In progress', 'Done', 'Others']);
    expect(host.querySelector('.chart')?.getAttribute('role')).toBe('img');
    expect(await axeViolations(host)).toEqual([]);
  });

  it('shows the same counts as a table', async () => {
    const host = await render((h) => h.view.set('table'));
    expect(host.querySelector('.chart')).toBeNull();
    expect(host.querySelector('caption')?.textContent).toBe('Tickets by status');
    const rows = Array.from(host.querySelectorAll('tr')).map((r) => Array.from(r.querySelectorAll('th, td')).map((c) => c.textContent?.trim()));
    expect(rows).toEqual([
      ['Status', 'Tickets'],
      ['To do', '22'],
      ['In progress', '11'],
      ['Done', '0'],
      ['Others', '11'],
    ]);
    expect(await axeViolations(host)).toEqual([]);
  });
});
