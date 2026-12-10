/**
 * Tests of the slices of a chart (L14-US02): labels as the API gives them,
 * dates per day, week and month and ranges of numbers formatted in the
 * reader's locale, the empty value kept, "Others" when values were left
 * out, status categories colored, and the summary read to screen readers.
 */
import { Counts } from 'ui';

import { bucketLabel, chartSummary, countSlices } from './count-slices';

const translate = (key: string, params?: Record<string, string>) => `${key}${params ? JSON.stringify(params) : ''}`;
const text = { locale: 'en-US', translate };

function counts(overrides: Partial<Counts>): Counts {
  return { field: 'status', period: null, width: null, ordered: false, total: 0, others: 0, buckets: [], ...overrides };
}

describe('the slices of a chart', () => {
  it('keeps the labels of values, colors statuses, puts the rest in Others', () => {
    const slices = countSlices(
      counts({
        others: 6,
        buckets: [
          { value: 'todo', label: 'To do', count: 3, category: 'todo' },
          { value: 'review', label: 'In review', count: 2, category: 'in_progress' },
          { value: 'archived', label: 'Archived', count: 1, category: 'unknown' },
          { value: null, label: 'None', count: 1, category: null },
        ],
      }),
      text,
    );
    expect(slices).toEqual([
      { key: 'todo', label: 'To do', count: 3, tone: 'todo' },
      { key: 'review', label: 'In review', count: 2, tone: 'progress' },
      { key: 'archived', label: 'Archived', count: 1, tone: null },
      { key: '∅', label: 'None', count: 1, tone: null },
      { key: '…others', label: 'dashboards.chart.others', count: 6, others: true },
    ]);
    expect(countSlices(counts({ buckets: [{ value: 'a', label: 'A', count: 1, category: null }] }), text)).toHaveLength(1);
  });

  it('formats dates per period and ranges of numbers in the locale', () => {
    expect(bucketLabel(counts({ period: 'day' }), '2026-12-10', '2026-12-10', text)).toBe('Dec 10, 2026');
    expect(bucketLabel(counts({ period: 'week' }), '2026-12-07', '2026-12-07', text)).toBe('dashboards.chart.week{"date":"Dec 7, 2026"}');
    expect(bucketLabel(counts({ period: 'month' }), '2026-12-01', '2026-12-01', text)).toBe('December 2026');
    expect(bucketLabel(counts({ width: 0.5 }), '1.5', '1.5', text)).toBe('dashboards.chart.range{"from":"1.5","to":"2"}');
    expect(bucketLabel(counts({ width: 1000 }), '2000', '2000', { ...text, locale: 'fr-FR' })).toBe(
      'dashboards.chart.range{"from":"2 000","to":"3 000"}',
    );
    // The empty value keeps its label.
    expect(bucketLabel(counts({ period: 'day' }), null, 'None', text)).toBe('None');
  });

  it('says every value and its count', () => {
    expect(
      chartSummary(
        'By status',
        [
          { key: 'a', label: 'To do', count: 1200 },
          { key: 'b', label: 'Done', count: 3 },
        ],
        'en-US',
      ),
    ).toBe('By status: To do 1,200, Done 3');
  });
});
