/**
 * The workload heatmap's benchmark and gate (L17-US01-T03, §19: the
 * heatmap of 200 resources over 3 months in under a second): the real
 * heatmap page of the application built for production, its API answered
 * by the script with 200 resources, at each scale (28 days, 8 weeks, 6
 * months: three months and more of load in view).
 *
 * The second is shared: the API's answer for every resource over 3 months
 * is measured by the load test (`just load-test`, at most 500 ms at the
 * 95th percentile, 500 resources), the drawing here, from the answer to
 * the cells on screen (`GATE.renderMs`). Then the grid is scrolled frame by
 * frame through the 200 rows. Each scale is measured three times on fresh
 * pages; the medians must meet the gate. Results in dist/bench/
 * (heatmap.json, heatmap.md, a screenshot per scale).
 */
import { type Page, expect, test } from '@playwright/test';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';

import { mockApi } from '../e2e/fixtures';
import { type Stats, addDays, benchOut, machine, median, nextFrames, random, round, scrollFrames, stats } from './measure';

const SCALES = ['day', 'week', 'month'] as const;
const RESOURCES = 200;
const RUNS = 3;
const VIEWPORT = { width: 1600, height: 900 };
/** The day the heatmap opens on. */
const DATE = '2027-01-04';
const GATE = {
  /** The cells drawn at most this long after the API answered, in ms: half the second of §19, the API the other half. */
  renderMs: 500,
  /** 95 % of the scrolled frames within two refreshes at 60 Hz, as the Gantt's. */
  intervalP95Ms: 34,
  /** At most this share of the scrolled frames over 50 ms. */
  slowShare: 0.02,
};
const SLOW_MS = 50;
const SCROLLER = 'ui-heatmap .scroller';
/** A point inside the first cell, beside the row headers and under the column headers (`HEATMAP_SIZES`). */
const FIRST_CELL = { x: 240 + 36, y: 64 + 28 };

interface Run {
  readonly render: number;
  readonly fromNavigation: number;
  readonly interval: Stats;
  readonly slowShare: number;
  readonly canvasHeight: number;
}

interface ScaleResult {
  readonly scale: string;
  readonly runs: readonly Run[];
  readonly render: number;
  readonly fromNavigation: number;
  readonly intervalP95: number;
  readonly slowShare: number;
  readonly meetsGate: boolean;
}

const results: ScaleResult[] = [];

/** The last day of the month of `iso`. */
function endOfMonth(iso: string): string {
  const date = new Date(`${iso.slice(0, 8)}01T00:00:00Z`);
  date.setUTCMonth(date.getUTCMonth() + 1);
  date.setUTCDate(0);
  return date.toISOString().slice(0, 10);
}

/** The periods of a heatmap at `scale` from `from` to `to`. */
function periodsOf(scale: string, from: string, to: string): { start: string; end: string }[] {
  const periods = [];
  for (let start = from; start <= to; ) {
    const end = scale === 'day' ? start : scale === 'week' ? addDays(start, 6) : endOfMonth(start);
    periods.push({ start, end: end > to ? to : end });
    start = addDays(end, 1);
  }
  return periods;
}

/** The heatmap API's answer for `url`: 200 resources, loads around their capacity, some overloaded, some absent. */
function answer(url: URL): object {
  const scale = url.searchParams.get('scale') ?? 'week';
  const periods = periodsOf(scale, url.searchParams.get('from') ?? DATE, url.searchParams.get('to') ?? DATE);
  const next = random(447);
  const rows = Array.from({ length: RESOURCES }, (_, i) => {
    const capacity = periods.map((p) => {
      const days = (Date.parse(p.end) - Date.parse(p.start)) / 86_400_000 + 1;
      return Math.round(420 * days * (scale === 'day' && new Date(p.start).getUTCDay() % 6 === 0 ? 0 : 5 / 7));
    });
    const load = capacity.map((c) => Math.round(c * next() * 1.3));
    return {
      resource: { id: `r-${i}`, kind: i % 5 === 4 ? 'generic' : 'person', displayName: `Resource ${i + 1}`, jobTitle: 'Developer', linked: i % 5 !== 4 },
      load,
      provisional: load.map((l) => (next() < 0.1 ? Math.round(l / 2) : 0)),
      hidden: load.map((l) => (next() < 0.1 ? Math.round(l / 3) : 0)),
      capacity,
      scheduled: capacity,
    };
  });
  return { scale, periods, rows, tolerancePercent: 10, includeProvisional: true };
}

async function mockHeatmap(page: Page): Promise<void> {
  await page.route('**/api/v1/teams', (route) => route.fulfill({ json: { items: [], canManage: false } }));
  await page.route('**/api/v1/nodes?*', (route) => route.fulfill({ json: { items: [], nextCursor: null } }));
  await page.route('**/api/v1/workload/heatmap?*', (route) => route.fulfill({ json: answer(new URL(route.request().url())) }));
}

/** Opens the heatmap at `scale` on a fresh page and measures it. */
async function measure(page: Page, scale: string, out: string, screenshot: boolean): Promise<Run> {
  await page.setViewportSize(VIEWPORT);
  await page.addInitScript(
    ([x, y]) => {
      // When the heatmap's answer comes (the application reads through fetch).
      const fetched = window.fetch.bind(window);
      window.fetch = async (...args: Parameters<typeof fetch>) => {
        const response = await fetched(...args);
        const url = typeof args[0] === 'string' ? args[0] : args[0] instanceof URL ? args[0].href : args[0].url;
        if (url.includes('/api/v1/workload/heatmap?')) window.benchAnsweredAt = performance.now();
        return response;
      };
      // From then, each frame: is the first cell drawn, in another color than the background?
      const watch = () => {
        const canvas = document.querySelector<HTMLCanvasElement>('ui-heatmap canvas');
        if (window.benchAnsweredAt !== undefined && canvas && canvas.width > 0) {
          const ratio = window.devicePixelRatio || 1;
          const context = canvas.getContext('2d');
          const at = (px: number, py: number) => context?.getImageData(px * ratio, py * ratio, 1, 1).data.join(',');
          const cell = at(x, y);
          if (cell && cell !== '0,0,0,0' && cell !== at(4, 4)) {
            window.benchDrawnAt = performance.now();
            return;
          }
        }
        requestAnimationFrame(watch);
      };
      requestAnimationFrame(watch);
    },
    [FIRST_CELL.x, FIRST_CELL.y] as const,
  );
  await page.goto(`/workload/heatmap?scale=${scale}&date=${DATE}`);
  await expect(page.locator('app-heatmap-page .summary')).toContainText(`Resources: ${RESOURCES}`);
  await page.waitForFunction(() => window.benchDrawnAt !== undefined, undefined, { polling: 'raf', timeout: 30_000 });
  const [render, fromNavigation] = await page.evaluate(() => [window.benchDrawnAt! - window.benchAnsweredAt!, window.benchDrawnAt!]);

  // Down through the 200 rows a row height a frame, then back up and sideways.
  const intervals = [...(await scrollFrames(page, SCROLLER, 120, 0, 56)), ...(await scrollFrames(page, SCROLLER, 120, 8, -100))];
  // Only the view is drawn: the canvas is the size of the screen, never of the 200 rows.
  const canvasHeight = await page.locator('ui-heatmap canvas').evaluate((canvas: HTMLCanvasElement) => canvas.getBoundingClientRect().height);
  if (screenshot) {
    await page.evaluate((selector) => document.querySelector<HTMLElement>(selector)?.scrollTo(0, 0), SCROLLER);
    await nextFrames(page);
    await page.screenshot({ path: join(out, `heatmap-${scale}.png`) });
  }
  const interval = stats(intervals);
  return {
    render: round(render),
    fromNavigation: round(fromNavigation),
    interval: { count: interval.count, p50: round(interval.p50), p95: round(interval.p95), max: round(interval.max) },
    slowShare: intervals.filter((ms) => ms > SLOW_MS).length / Math.max(1, intervals.length),
    canvasHeight,
  };
}

test.describe.configure({ mode: 'serial' });

for (const scale of SCALES) {
  test(`the heatmap of ${RESOURCES} resources is drawn within ${GATE.renderMs} ms of its answer and scrolls smoothly, ${scale} scale`, async ({
    browser,
  }, testInfo) => {
    const out = benchOut(testInfo);
    const runs: Run[] = [];
    for (let run = 0; run < RUNS; run++) {
      const context = await browser.newContext();
      const page = await context.newPage();
      await mockApi(page, { language: 'en', theme: 'light' });
      await mockHeatmap(page);
      runs.push(await measure(page, scale, out, run === 0));
      await context.close();
    }
    const result = {
      scale,
      runs,
      render: round(median(runs.map((r) => r.render))),
      fromNavigation: round(median(runs.map((r) => r.fromNavigation))),
      intervalP95: round(median(runs.map((r) => r.interval.p95))),
      slowShare: round(median(runs.map((r) => r.slowShare)) * 100) / 100,
    };
    const meetsGate = result.render <= GATE.renderMs && result.intervalP95 <= GATE.intervalP95Ms && result.slowShare <= GATE.slowShare;
    results.push({ ...result, meetsGate });

    expect(Math.max(...runs.map((r) => r.canvasHeight)), 'the canvas covers the view only').toBeLessThanOrEqual(VIEWPORT.height);
    expect(result.render, 'cells drawn after the API answered (ms)').toBeLessThanOrEqual(GATE.renderMs);
    expect(result.intervalP95, '95th percentile of the scrolled frames (ms)').toBeLessThanOrEqual(GATE.intervalP95Ms);
    expect(result.slowShare, `share of the scrolled frames over ${SLOW_MS} ms`).toBeLessThanOrEqual(GATE.slowShare);
  });
}

test.afterAll(async ({ browser }, testInfo) => {
  const out = benchOut(testInfo);
  const host = await machine(browser.version());
  writeFileSync(join(out, 'heatmap.json'), `${JSON.stringify({ machine: { ...host, viewport: VIEWPORT, resources: RESOURCES, runs: RUNS, gate: GATE }, results }, null, 2)}\n`);
  const lines = [
    '## Heatmap rendering benchmark (§19, gate)',
    '',
    `The real heatmap page, ${RESOURCES} resources, ${VIEWPORT.width} × ${VIEWPORT.height}, ${host.browser} headless, ${host.cpu} ` +
      `(${host.cpus} CPUs). Medians of ${RUNS} runs. Gate: cells drawn within ${GATE.renderMs} ms of the API's answer ` +
      `(the answer itself is the load test's), 95 % of the scrolled frames within ${GATE.intervalP95Ms} ms, ` +
      `at most ${round(GATE.slowShare * 100)} % over ${SLOW_MS} ms.`,
    '',
    '| Scale | Drawn (ms after the answer) | Drawn (ms after the navigation) | Interval p95 | Over 50 ms | Gate |',
    '| --- | ---: | ---: | ---: | ---: | --- |',
    ...results.map(
      (r) => `| ${r.scale} | ${r.render} | ${r.fromNavigation} | ${r.intervalP95} | ${round(r.slowShare * 100)} % | ${r.meetsGate ? 'met' : '**missed**'} |`,
    ),
    '',
  ];
  writeFileSync(join(out, 'heatmap.md'), lines.join('\n'));
});
