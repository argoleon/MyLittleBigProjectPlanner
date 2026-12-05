/**
 * The Gantt rendering benchmark and gate (L12-US01, #348): the real Gantt
 * page of the application built for production, its API answered by the
 * script (`page.route`, as the mocked end-to-end tests do) with 5,000
 * tickets in 50 projects and 2,000 dependencies, at each scale.
 *
 * Each scale is measured three times, each run on a fresh page: how long
 * after the API's answer the rows are drawn, then the intervals between
 * animation frames while scrolling (real wheel input, frame by frame
 * vertically and sideways, jumps across the timeline) — the table part
 * beside the timeline follows, so this is what a member feels — and
 * Chromium's long animation frames. The medians of the three runs must
 * meet the gate (`GATE`); the results go to dist/bench/ (gantt.json,
 * gantt.md, a screenshot per scale, a Chromium trace of the week scale).
 */
import { type Page, expect, test } from '@playwright/test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

import { mockApi } from '../e2e/fixtures';

const SCALES = ['week', 'day', 'month', 'quarter'] as const;
const PROJECTS = 50;
const TICKETS_PER_PROJECT = 100;
const ROWS = PROJECTS * TICKETS_PER_PROJECT;
const LINKS = 2_000;
const RUNS = 3;
const VIEWPORT = { width: 1600, height: 900 };
/** What the medians of the runs must meet, at each scale (§19: smooth scrolling over 5,000 rows). */
const GATE = {
  /** The rows drawn at most this long after the API answered, in ms. */
  firstRenderMs: 1_500,
  /**
   * 95 % of the scrolled frames within this interval: two refreshes at
   * 60 Hz (30 frames a second). Intervals come in refreshes, one late
   * frame lasting 33.3 to 33.4 ms with the timers' jitter: the gate allows
   * that, not a third refresh (50 ms).
   */
  intervalP95Ms: 34,
  /** At most this share of the scrolled frames over 50 ms. */
  slowShare: 0.02,
};
/** A frame over this is slow. */
const SLOW_MS = 50;
const QUERY = 'project IN descendantsOf("PORTF-BENCH") ORDER BY start';

interface Stats {
  readonly count: number;
  readonly p50: number;
  readonly p95: number;
  readonly max: number;
}

interface Run {
  readonly firstRender: number;
  readonly interval: Stats;
  readonly slowShare: number;
  readonly longFrames: number;
  readonly rowsInPage: number;
}

interface ScaleResult {
  readonly scale: string;
  readonly runs: readonly Run[];
  /** Medians of the runs. */
  readonly firstRender: number;
  readonly intervalP50: number;
  readonly intervalP95: number;
  readonly slowShare: number;
  readonly longFrames: number;
  readonly rowsInPage: number;
  readonly meetsGate: boolean;
}

const results: ScaleResult[] = [];

declare global {
  interface Window {
    /** When the Gantt's answer came, in ms since the navigation (set below). */
    benchAnsweredAt?: number;
    /** Long animation frames, from the start (set below). */
    benchLongFrames?: number[];
  }
}

function stats(values: readonly number[]): Stats {
  if (values.length === 0) return { count: 0, p50: 0, p95: 0, max: 0 };
  const sorted = [...values].sort((a, b) => a - b);
  const at = (q: number) => sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))];
  return { count: values.length, p50: at(0.5), p95: at(0.95), max: sorted[sorted.length - 1] };
}

const median = (values: readonly number[]) => stats(values).p50;
const round = (value: number) => Math.round(value * 100) / 100;

/** `iso` moved by `days`. */
function addDays(iso: string, days: number): string {
  const date = new Date(`${iso}T00:00:00Z`);
  date.setUTCDate(date.getUTCDate() + days);
  return date.toISOString().slice(0, 10);
}

/** A deterministic pseudo-random sequence (mulberry32). */
function random(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** The Gantt API's answer: 50 projects of 100 tickets over two years, some milestones, 2,000 dependencies, some not met. */
function syntheticAnswer(): object {
  const next = random(348);
  const type = (milestone: boolean) => ({
    id: milestone ? 't-milestone' : 't-task',
    key: milestone ? 'milestone' : 'task',
    label: milestone ? 'Milestone' : 'Task',
    labelTranslations: { en: milestone ? 'Milestone' : 'Task' },
    icon: milestone ? 'flag' : 'task_alt',
    color: 'task',
    isSubtask: false,
    isMilestone: milestone,
    parentIds: [],
  });
  const status = { id: 's-todo', key: 'todo', label: 'To do', category: 'todo' };
  const projects = [];
  const rows: { id: string; startDate: string; dueDate: string; [key: string]: unknown }[] = [];
  for (let p = 0; p < PROJECTS; p++) {
    const key = `P${String(p).padStart(2, '0')}`;
    const opens = addDays('2026-01-05', p * 7);
    let start = opens;
    let end = opens;
    for (let t = 0; t < TICKETS_PER_PROJECT; t++) {
      const milestone = t % 25 === 24;
      const startDate = addDays(opens, Math.floor(next() * 600));
      const dueDate = milestone ? startDate : addDays(startDate, 2 + Math.floor(next() * 20));
      start = startDate < start ? startDate : start;
      end = dueDate > end ? dueDate : end;
      rows.push({
        id: `i-${p}-${t}`,
        key: `${key}-${t + 1}`,
        summary: `Ticket ${t + 1} of project ${key}`,
        projectId: `p-${p}`,
        type: type(milestone),
        status,
        assignee: t % 3 === 0 ? null : { id: `a-${t % 40}`, name: `Member ${t % 40}` },
        startDate,
        dueDate,
        progress: Math.floor(next() * 100),
        milestone,
        version: 1,
        assignmentCount: 0,
      });
    }
    projects.push({ id: `p-${p}`, key, name: `Project ${key}`, start, end, progress: 0, canEdit: true });
  }
  const dependencies = Array.from({ length: LINKS }, (_, i) => {
    const successor = rows[100 + Math.floor(next() * (rows.length - 100))];
    const predecessor = rows[Math.max(0, rows.indexOf(successor) - 1 - Math.floor(next() * 150))];
    const earliestStart = addDays(predecessor.dueDate, 1);
    return {
      id: `l-${i}`,
      predecessorId: predecessor.id,
      successorId: successor.id,
      lagDays: 0,
      earliestStart,
      violated: successor.startDate < earliestStart,
    };
  });
  return { projects, rows, dependencies, truncated: false, maxRows: ROWS };
}

const ANSWER = syntheticAnswer();

/** Scrolls the timeline by (`dx`, `dy`) on each of `count` animation frames: the intervals between them. */
function scrollFrames(page: Page, count: number, dx: number, dy: number): Promise<number[]> {
  return page.evaluate(
    ([count, dx, dy]) =>
      new Promise<number[]>((resolve) => {
        const scroller = document.querySelector<HTMLElement>('ui-gantt-timeline .scroller');
        if (!scroller) throw new Error('no timeline');
        const stamps: number[] = [];
        const step = (time: number) => {
          stamps.push(time);
          if (stamps.length > count) {
            resolve(stamps.slice(1).map((stamp, index) => stamp - stamps[index]));
            return;
          }
          scroller.scrollTop += dy;
          scroller.scrollLeft += dx;
          requestAnimationFrame(step);
        };
        requestAnimationFrame(step);
      }),
    [count, dx, dy] as const,
  );
}

/** Waits for `count` animation frames. */
function nextFrames(page: Page, count = 2): Promise<void> {
  return page.evaluate(
    (count) =>
      new Promise<void>((resolve) => {
        let left = count;
        const tick = () => (--left <= 0 ? resolve() : requestAnimationFrame(tick));
        requestAnimationFrame(tick);
      }),
    count,
  );
}

/** The rows of the table part in the page now. */
const rowsInPage = (page: Page) => page.locator('app-gantt-page .body [role="row"]').count();

/** Opens the Gantt at `scale` on a fresh page and measures it; a screenshot and a trace when asked. */
async function measure(page: Page, scale: string, out: string, extras: { screenshot: boolean; trace: boolean }): Promise<Run> {
  await page.setViewportSize(VIEWPORT);
  await page.addInitScript(() => {
    // When the Gantt's answer comes (the application reads through fetch).
    const fetched = window.fetch.bind(window);
    window.fetch = async (...args: Parameters<typeof fetch>) => {
      const response = await fetched(...args);
      const url = typeof args[0] === 'string' ? args[0] : args[0] instanceof URL ? args[0].href : args[0].url;
      if (url.endsWith('/api/v1/gantt')) window.benchAnsweredAt = performance.now();
      return response;
    };
    // Long animation frames (Chromium), counted from the start.
    const long: number[] = [];
    window.benchLongFrames = long;
    try {
      new PerformanceObserver((list) => {
        for (const entry of list.getEntries()) long.push(entry.duration);
      }).observe({ type: 'long-animation-frame', buffered: true });
    } catch {
      // Not supported: none counted.
    }
  });
  await page.route('**/api/v1/gantt', (route) => route.fulfill({ json: ANSWER }));
  await page.goto(`/gantt?q=${encodeURIComponent(QUERY)}&scale=${scale}`);
  // The rows drawn: in the table part, and the canvas on the frames after.
  await page.waitForFunction(() => document.querySelectorAll('app-gantt-page .body [role="row"]').length > 0, undefined, {
    polling: 'raf',
    timeout: 30_000,
  });
  await nextFrames(page);
  const firstRender = await page.evaluate(() => performance.now() - (window.benchAnsweredAt ?? performance.now()));
  await expect(page.locator('ui-gantt-timeline .scroller')).toBeVisible();
  const longBefore = await page.evaluate(() => window.benchLongFrames?.length ?? 0);
  if (extras.trace) await page.context().browser()?.startTracing(page, { screenshots: false });

  // Real wheel input over the timeline.
  const timeline = (await page.locator('ui-gantt-timeline .scroller').boundingBox())!;
  await page.mouse.move(timeline.x + timeline.width / 2, timeline.y + timeline.height / 2);
  for (let i = 0; i < 40; i++) {
    await page.mouse.wheel(0, 240);
    await nextFrames(page, 1);
  }
  await nextFrames(page);
  // Frame by frame: down, right, back up and left together.
  const intervals = [
    ...(await scrollFrames(page, 120, 0, 120)),
    ...(await scrollFrames(page, 120, 60, 0)),
    ...(await scrollFrames(page, 120, -40, -200)),
  ];
  let rows = await rowsInPage(page);
  // Jumps across the timeline.
  for (const [x, y] of [
    [0.9, 0.9],
    [0.1, 0.5],
    [0.5, 0.1],
    [0.7, 0.3],
    [0.2, 0.8],
  ]) {
    await page.evaluate(
      ([x, y]) => {
        const scroller = document.querySelector<HTMLElement>('ui-gantt-timeline .scroller');
        if (!scroller) return;
        scroller.scrollLeft = x * (scroller.scrollWidth - scroller.clientWidth);
        scroller.scrollTop = y * (scroller.scrollHeight - scroller.clientHeight);
      },
      [x, y] as const,
    );
    await nextFrames(page);
    rows = Math.max(rows, await rowsInPage(page));
  }
  if (extras.trace) {
    const trace = await page.context().browser()?.stopTracing();
    if (trace) writeFileSync(join(out, 'gantt-week-trace.json'), trace);
  }
  if (extras.screenshot) {
    await page.evaluate(() => {
      const scroller = document.querySelector<HTMLElement>('ui-gantt-timeline .scroller');
      if (scroller) scroller.scrollTop = 0;
    });
    await nextFrames(page);
    await page.screenshot({ path: join(out, `gantt-${scale}.png`) });
    if (scale === 'week') {
      await page.evaluate(() => (document.documentElement.dataset['theme'] = 'dark'));
      await nextFrames(page);
      await page.screenshot({ path: join(out, 'gantt-week-dark.png') });
    }
  }
  const longFrames = await page.evaluate(
    (before) => (window.benchLongFrames ?? []).slice(before).filter((ms) => ms > 50).length,
    longBefore,
  );
  const interval = stats(intervals);
  return {
    firstRender: round(firstRender),
    interval: { count: interval.count, p50: round(interval.p50), p95: round(interval.p95), max: round(interval.max) },
    slowShare: intervals.filter((ms) => ms > SLOW_MS).length / Math.max(1, intervals.length),
    longFrames,
    rowsInPage: rows,
  };
}

test.describe.configure({ mode: 'serial' });

for (const scale of SCALES) {
  test(`5,000 tickets and 2,000 dependencies open and scroll smoothly at the ${scale} scale`, async ({ browser }) => {
    const out = join(test.info().config.rootDir, '..', 'dist', 'bench');
    mkdirSync(out, { recursive: true });
    const runs: Run[] = [];
    for (let run = 0; run < RUNS; run++) {
      // A fresh page each time, the API mocked as in the end-to-end tests.
      const context = await browser.newContext();
      const page = await context.newPage();
      await mockApi(page, { language: 'en', theme: 'light' });
      runs.push(await measure(page, scale, out, { screenshot: run === 0, trace: run === 0 && scale === 'week' }));
      await context.close();
    }
    const result: ScaleResult = {
      scale,
      runs,
      firstRender: round(median(runs.map((r) => r.firstRender))),
      intervalP50: round(median(runs.map((r) => r.interval.p50))),
      intervalP95: round(median(runs.map((r) => r.interval.p95))),
      slowShare: round(median(runs.map((r) => r.slowShare)) * 100) / 100,
      longFrames: median(runs.map((r) => r.longFrames)),
      rowsInPage: Math.max(...runs.map((r) => r.rowsInPage)),
      meetsGate: false,
    };
    const meetsGate =
      result.firstRender <= GATE.firstRenderMs && result.intervalP95 <= GATE.intervalP95Ms && result.slowShare <= GATE.slowShare;
    results.push({ ...result, meetsGate });

    // Only the rows in view are in the page, never the 5,000.
    expect(result.rowsInPage).toBeLessThan(100);
    // The gate, on the medians.
    expect(result.firstRender, 'rows drawn after the API answered (ms)').toBeLessThanOrEqual(GATE.firstRenderMs);
    expect(result.intervalP95, '95th percentile of the scrolled frames (ms)').toBeLessThanOrEqual(GATE.intervalP95Ms);
    expect(result.slowShare, `share of the scrolled frames over ${SLOW_MS} ms`).toBeLessThanOrEqual(GATE.slowShare);
  });
}

test.afterAll(async ({ browser }, testInfo) => {
  const out = join(testInfo.config.rootDir, '..', 'dist', 'bench');
  mkdirSync(out, { recursive: true });
  const cpus = (await import('node:os')).cpus();
  const machine = {
    cpu: cpus[0]?.model.trim() ?? 'unknown CPU',
    browser: `Chromium ${browser.version()}`,
    cpus: cpus.length,
    viewport: VIEWPORT,
    rows: ROWS,
    links: LINKS,
    runs: RUNS,
    gate: GATE,
  };
  writeFileSync(join(out, 'gantt.json'), `${JSON.stringify({ machine, results }, null, 2)}\n`);
  const percent = (share: number) => `${round(share * 100)} %`;
  const lines = [
    '## Gantt rendering benchmark (L12, gate)',
    '',
    `The real Gantt page, ${ROWS.toLocaleString('en')} tickets in ${PROJECTS} projects, ${LINKS.toLocaleString('en')} dependencies, ` +
      `${VIEWPORT.width} × ${VIEWPORT.height}, ${machine.browser} headless, ${machine.cpu} (${machine.cpus} CPUs). ` +
      `Medians of ${RUNS} runs. Gate: rows drawn within ${GATE.firstRenderMs} ms of the API's answer, 95 % of the scrolled frames ` +
      `within ${GATE.intervalP95Ms} ms, at most ${percent(GATE.slowShare)} over ${SLOW_MS} ms.`,
    '',
    '| Scale | First render (ms after the answer) | Interval p50 | Interval p95 | Over 50 ms | Long frames | Rows in the page | Gate |',
    '| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |',
    ...results.map(
      (r) =>
        `| ${r.scale} | ${r.firstRender} | ${r.intervalP50} | ${r.intervalP95} | ${percent(r.slowShare)} | ${r.longFrames} | ` +
        `${r.rowsInPage} | ${r.meetsGate ? 'met' : '**missed**'} |`,
    ),
    '',
  ];
  writeFileSync(join(out, 'gantt.md'), lines.join('\n'));
});
