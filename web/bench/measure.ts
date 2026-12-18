/**
 * What the benchmarks share (`just web-bench`): statistics, a
 * deterministic random sequence, animation frames, and where results go.
 */
import type { Page, TestInfo } from '@playwright/test';
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';

declare global {
  interface Window {
    /** When the measured answer of the API came, in ms since the navigation (set by each benchmark). */
    benchAnsweredAt?: number;
    /** Long animation frames, from the start (set by each benchmark). */
    benchLongFrames?: number[];
    /** When the measured view was drawn, in ms since the navigation. */
    benchDrawnAt?: number;
  }
}

export interface Stats {
  readonly count: number;
  readonly p50: number;
  readonly p95: number;
  readonly max: number;
}

export function stats(values: readonly number[]): Stats {
  if (values.length === 0) return { count: 0, p50: 0, p95: 0, max: 0 };
  const sorted = [...values].sort((a, b) => a - b);
  const at = (q: number) => sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))];
  return { count: values.length, p50: at(0.5), p95: at(0.95), max: sorted[sorted.length - 1] };
}

export const median = (values: readonly number[]) => stats(values).p50;
export const round = (value: number) => Math.round(value * 100) / 100;

/** `iso` moved by `days`. */
export function addDays(iso: string, days: number): string {
  const date = new Date(`${iso}T00:00:00Z`);
  date.setUTCDate(date.getUTCDate() + days);
  return date.toISOString().slice(0, 10);
}

/** A deterministic pseudo-random sequence (mulberry32). */
export function random(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** Waits for `count` animation frames. */
export function nextFrames(page: Page, count = 2): Promise<void> {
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

/** Scrolls `selector` by (`dx`, `dy`) on each of `count` animation frames: the intervals between them. */
export function scrollFrames(page: Page, selector: string, count: number, dx: number, dy: number): Promise<number[]> {
  return page.evaluate(
    ([selector, count, dx, dy]) =>
      new Promise<number[]>((resolve) => {
        const scroller = document.querySelector<HTMLElement>(selector);
        if (!scroller) throw new Error(`no ${selector}`);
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
    [selector, count, dx, dy] as const,
  );
}

/** The folder of the results, web/dist/bench/, created. */
export function benchOut(testInfo: TestInfo): string {
  const out = join(testInfo.config.rootDir, '..', 'dist', 'bench');
  mkdirSync(out, { recursive: true });
  return out;
}

/** The machine, for the reports. */
export async function machine(browserVersion: string): Promise<{ cpu: string; cpus: number; browser: string }> {
  const cpus = (await import('node:os')).cpus();
  return { cpu: cpus[0]?.model.trim() ?? 'unknown CPU', cpus: cpus.length, browser: `Chromium ${browserVersion}` };
}
