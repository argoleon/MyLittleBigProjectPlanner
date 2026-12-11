import { CountSlice, CountTone, Counts, formatLocalDate, formatNumber } from 'ui';

/** What naming the buckets needs from the reader's language. */
export interface SliceText {
  readonly locale: string;
  readonly translate: (key: string, params?: Record<string, string>) => string;
}

const TONES: Readonly<Record<string, CountTone>> = { todo: 'todo', in_progress: 'progress', done: 'done' };

/** The name of a bucket: dates per period and ranges of numbers formatted, other labels as the API gives them. */
export function bucketLabel(counts: Counts, value: string | null, label: string, text: SliceText): string {
  if (value === null) return label;
  switch (counts.period) {
    case 'day':
      return formatLocalDate(value, text.locale, { dateStyle: 'medium' });
    case 'week':
      return text.translate('dashboards.chart.week', { date: formatLocalDate(value, text.locale, { dateStyle: 'medium' }) });
    case 'month':
      return formatLocalDate(value, text.locale, { month: 'long', year: 'numeric' });
  }
  if (counts.width !== null) {
    const from = Number(value);
    const to = from + counts.width;
    return text.translate('dashboards.chart.range', {
      from: formatNumber(from, text.locale),
      to: formatNumber(Math.round(to * 1e9) / 1e9, text.locale),
    });
  }
  return label;
}

/** The slices of a chart of `counts`: its buckets, then "Others" when some values were left out. */
export function countSlices(counts: Counts, text: SliceText): CountSlice[] {
  const slices: CountSlice[] = counts.buckets.map((bucket) => ({
    key: bucket.value ?? '∅',
    label: bucketLabel(counts, bucket.value, bucket.label, text),
    count: bucket.count,
    tone: bucket.category ? (TONES[bucket.category] ?? null) : null,
  }));
  if (counts.others > 0) {
    slices.push({ key: '…others', label: text.translate('dashboards.chart.others'), count: counts.others, others: true });
  }
  return slices;
}

/** What a chart says as a whole: each value and its count. */
export function chartSummary(title: string, slices: readonly CountSlice[], locale: string): string {
  return `${title}: ${slices.map((s) => `${s.label} ${formatNumber(s.count, locale)}`).join(', ')}`;
}
