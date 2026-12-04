/**
 * The Gantt rendering benchmark (L12-US01): 5,000 rows and 2,000
 * dependencies of synthetic data on the benchmark page, at each scale.
 * It measures the first frame, then scrolls: real wheel input, a frame by
 * frame vertical and horizontal scroll, and jumps across the timeline;
 * for each frame drawn the engine's drawing time, and between animation
 * frames the interval the browser kept. A Chromium performance trace of
 * the week scale is kept too.
 *
 * Reports only (dist/bench/gantt.json and gantt.md, `just gantt-bench`):
 * the target is every frame drawn in under 16 ms on the reference
 * machine; #348 turns it into a gate. It checks one thing: only the rows
 * in view are drawn.
 */
import { type Page, expect, test } from '@playwright/test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const SCALES = ['week', 'day', 'month', 'quarter'] as const;
const ROWS = 5_000;
const LINKS = 2_000;
const VIEWPORT = { width: 1600, height: 900 };
/** A frame within the 60 Hz budget. */
const TARGET_MS = 16;
/** Longer than this between two animation frames: one dropped at least. */
const DROPPED_MS = 25;

interface Frame {
  readonly ms: number;
  readonly rows: number;
  readonly links: number;
}

interface Stats {
  readonly count: number;
  readonly p50: number;
  readonly p95: number;
  readonly max: number;
}

interface ScaleResult {
  readonly scale: string;
  /** When the first frame was drawn, in milliseconds since the navigation. */
  readonly firstFrameAt: number;
  /** How long it took to draw. */
  readonly firstDraw: number;
  /** Drawing times of the scrolled frames. */
  readonly draw: Stats;
  /** Intervals between animation frames while scrolling frame by frame. */
  readonly interval: Stats;
  readonly dropped: number;
  /** Long animation frames (over 50 ms) reported by the browser. */
  readonly longFrames: number;
  readonly maxRows: number;
  readonly maxLinks: number;
  readonly meetsTarget: boolean;
}

const results: ScaleResult[] = [];

declare global {
  interface Window {
    /** Set by the benchmark page (projects/gantt-bench). */
    ganttBench?: {
      readonly frames: Frame[];
      readonly firstFrameAt: number | null;
      readonly today: number;
      readonly engine: { scrollToDay(day: number): void };
    };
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

const round = (value: number) => Math.round(value * 100) / 100;

/** The frames the engine drew so far. */
function frames(page: Page): Promise<Frame[]> {
  return page.evaluate(() =>
    (window.ganttBench?.frames ?? []).map(({ ms, rows, links }) => ({ ms, rows, links })),
  );
}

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

test.describe.configure({ mode: 'serial' });

for (const scale of SCALES) {
  test(`5,000 rows and 2,000 dependencies scroll at the ${scale} scale`, async ({
    page,
    browser,
  }) => {
    await page.addInitScript(() => {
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
    await page.goto(`/?rows=${ROWS}&links=${LINKS}&scale=${scale}`);
    await page.waitForFunction(() => (window.ganttBench?.firstFrameAt ?? null) !== null);
    const first = await page.evaluate(() => ({
      at: window.ganttBench?.firstFrameAt ?? 0,
      draw: window.ganttBench?.frames[0]?.ms ?? 0,
    }));
    const longBefore = await page.evaluate(() => window.benchLongFrames?.length ?? 0);
    const tracing = scale === 'week';
    if (tracing) await browser.startTracing(page, { screenshots: false });
    const start = (await frames(page)).length;

    // Real wheel input over the timeline.
    await page.mouse.move(VIEWPORT.width / 2, VIEWPORT.height / 2);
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
    }
    if (tracing) {
      const trace = await browser.stopTracing();
      const out = join(test.info().config.rootDir, '..', 'dist', 'bench');
      mkdirSync(out, { recursive: true });
      writeFileSync(join(out, 'gantt-week-trace.json'), trace);
    }

    // What it looks like, for the reviewers: back at today, light and dark.
    const out = join(test.info().config.rootDir, '..', 'dist', 'bench');
    mkdirSync(out, { recursive: true });
    await page.evaluate(() => {
      const scroller = document.querySelector<HTMLElement>('ui-gantt-timeline .scroller');
      if (scroller) scroller.scrollTop = 0;
    });
    await page.evaluate(() => window.ganttBench?.engine.scrollToDay(window.ganttBench.today));
    await nextFrames(page);
    await page.screenshot({ path: join(out, `gantt-${scale}.png`) });
    if (scale === 'week') {
      await page.evaluate(() => (document.documentElement.dataset['theme'] = 'dark'));
      await nextFrames(page);
      await page.screenshot({ path: join(out, 'gantt-week-dark.png') });
    }

    const scrolled = (await frames(page)).slice(start);
    const longFrames = await page.evaluate(
      (before) => (window.benchLongFrames ?? []).slice(before).filter((ms) => ms > 50).length,
      longBefore,
    );
    const draw = stats(scrolled.map((frame) => frame.ms));
    const interval = stats(intervals);
    const result: ScaleResult = {
      scale,
      firstFrameAt: round(first.at),
      firstDraw: round(first.draw),
      draw: { count: draw.count, p50: round(draw.p50), p95: round(draw.p95), max: round(draw.max) },
      interval: {
        count: interval.count,
        p50: round(interval.p50),
        p95: round(interval.p95),
        max: round(interval.max),
      },
      dropped: intervals.filter((ms) => ms > DROPPED_MS).length,
      longFrames,
      maxRows: Math.max(...scrolled.map((frame) => frame.rows)),
      maxLinks: Math.max(...scrolled.map((frame) => frame.links)),
      // The target is for scrolling: the first draw also reads the theme.
      meetsTarget: draw.max <= TARGET_MS,
    };
    results.push(result);

    // Only the rows in view were drawn, never the 5,000.
    expect(draw.count).toBeGreaterThan(100);
    expect(result.maxRows).toBeLessThanOrEqual(Math.ceil((VIEWPORT.height - 48) / 36) + 1);
    expect(result.maxLinks).toBeLessThan(LINKS);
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
    targetMs: TARGET_MS,
  };
  writeFileSync(join(out, 'gantt.json'), `${JSON.stringify({ machine, results }, null, 2)}\n`);
  const lines = [
    '## Gantt rendering benchmark (L12-US01)',
    '',
    `${ROWS.toLocaleString('en')} rows, ${LINKS.toLocaleString('en')} dependencies, ${VIEWPORT.width} × ${VIEWPORT.height}, ` +
      `${machine.browser} headless, ${machine.cpu} (${machine.cpus} CPUs). Target: every scrolled frame drawn in under ${TARGET_MS} ms ` +
      '(reported only, not a gate yet).',
    '',
    '| Scale | First frame (ms after navigation) | First draw (ms) | Draw p50 | Draw p95 | Draw max | Frames | Interval p95 | Over 25 ms | Long frames | Rows drawn | Links drawn | Target |',
    '| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |',
    ...results.map(
      (r) =>
        `| ${r.scale} | ${r.firstFrameAt} | ${r.firstDraw} | ${r.draw.p50} | ${r.draw.p95} | ${r.draw.max} | ${r.draw.count} | ` +
        `${r.interval.p95} | ${r.dropped} | ${r.longFrames} | ${r.maxRows} | ${r.maxLinks} | ${r.meetsTarget ? 'met' : 'missed'} |`,
    ),
    '',
  ];
  writeFileSync(join(out, 'gantt.md'), lines.join('\n'));
});
