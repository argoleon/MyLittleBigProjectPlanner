/**
 * The initial load and its gate (L17-US01-T03, §19: the interface loads in
 * under 2 s), on the production stack: the build served by nginx
 * (compressed, its Content-Security-Policy) behind Traefik, the real API.
 * A signed-in member opens the application cold (cache disabled) over a
 * standard connection (`CONNECTION`, Chromium's network emulation), three
 * times; measured from the start of the navigation: when the home page is
 * up (its heading shown, the fonts loaded) and Chromium's largest
 * contentful paint. The median of the later of the two must stay within
 * the gate. Report in dist/bench/initial-load.md (and .json), with the
 * heaviest files.
 *
 * Runs with `just compose-e2e` only, signed in as the stack's admin
 * (E2E_ADMIN_EMAIL, E2E_ADMIN_SECRET): auth-stack.spec.ts changes the
 * password of E2E_MEMBER meanwhile.
 */
import { expect, test } from '@playwright/test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const email = process.env['E2E_ADMIN_EMAIL'];
const secret = process.env['E2E_ADMIN_SECRET'];

test.skip(!email || !secret, 'needs the compose stack (just compose-e2e)');

const RUNS = 3;
/** A standard office or home connection: 10 Mbit/s down, 2 up, 40 ms round trip. */
const CONNECTION = { downloadMbps: 10, uploadMbps: 2, latencyMs: 40 };
const GATE = { loadedMs: 2_000 };

interface Run {
  readonly homeUp: number;
  readonly largestPaint: number;
  readonly loaded: number;
  readonly transferredKb: number;
  readonly requests: number;
  /** The heaviest files, in KiB as transferred. */
  readonly heaviest: readonly { readonly path: string; readonly kb: number }[];
}

declare global {
  interface Window {
    /** The largest contentful paints, in ms since the navigation (set below). */
    loadPaints?: number[];
  }
}

const median = (values: readonly number[]) => [...values].sort((a, b) => a - b)[Math.floor(values.length / 2)];

test('the interface loads cold within 2 s over a standard connection', async ({ browser, browserName }, testInfo) => {
  test.skip(browserName !== 'chromium', 'network emulation is Chromium only');
  test.setTimeout(180_000);
  const context = await browser.newContext();
  await context.addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  const signIn = await context.newPage();
  await signIn.goto('/sign-in');
  await signIn.getByLabel('Email').fill(email!);
  await signIn.getByLabel('Password').fill(secret!);
  await signIn.getByRole('button', { name: 'Sign in' }).click();
  await expect(signIn.getByRole('heading', { level: 1 })).toHaveText('Home');
  await signIn.close();

  const runs: Run[] = [];
  for (let run = 0; run < RUNS; run++) {
    // A new page of the signed-in member, nothing cached.
    const page = await context.newPage();
    const cdp = await context.newCDPSession(page);
    await cdp.send('Network.enable');
    await cdp.send('Network.setCacheDisabled', { cacheDisabled: true });
    await cdp.send('Network.emulateNetworkConditions', {
      offline: false,
      latency: CONNECTION.latencyMs,
      downloadThroughput: (CONNECTION.downloadMbps * 1_000_000) / 8,
      uploadThroughput: (CONNECTION.uploadMbps * 1_000_000) / 8,
    });
    let transferred = 0;
    let requests = 0;
    const urls = new Map<string, string>();
    const sizes: { path: string; kb: number }[] = [];
    cdp.on('Network.responseReceived', (event) => urls.set(event.requestId, new URL(event.response.url).pathname));
    cdp.on('Network.loadingFinished', (event) => {
      transferred += event.encodedDataLength;
      requests += 1;
      sizes.push({ path: urls.get(event.requestId) ?? '?', kb: Math.round(event.encodedDataLength / 1024) });
    });
    await page.addInitScript(() => {
      const paints: number[] = [];
      window.loadPaints = paints;
      new PerformanceObserver((list) => {
        for (const entry of list.getEntries()) paints.push(entry.startTime);
      }).observe({ type: 'largest-contentful-paint', buffered: true });
    });

    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Home', { timeout: 60_000 });
    const homeUp = await page.evaluate(async () => {
      await document.fonts.ready;
      return performance.now();
    });
    // The largest paint is final once the page has settled.
    await page.waitForTimeout(1_000);
    const largestPaint = await page.evaluate(() => Math.max(0, ...(window.loadPaints ?? [])));
    runs.push({
      homeUp: Math.round(homeUp),
      largestPaint: Math.round(largestPaint),
      loaded: Math.round(Math.max(homeUp, largestPaint)),
      transferredKb: Math.round(transferred / 1024),
      requests,
      heaviest: sizes.sort((a, b) => b.kb - a.kb).slice(0, 5),
    });
    await page.close();
  }
  await context.close();

  const loaded = median(runs.map((r) => r.loaded));
  const out = join(testInfo.config.rootDir, '..', 'dist', 'bench');
  mkdirSync(out, { recursive: true });
  writeFileSync(join(out, 'initial-load.json'), `${JSON.stringify({ connection: CONNECTION, gate: GATE, runs }, null, 2)}\n`);
  const lines = [
    '## Initial load (§19, gate)',
    '',
    `The production stack (nginx behind Traefik, the real API), a signed-in member opening the home page cold over ` +
      `${CONNECTION.downloadMbps} Mbit/s down, ${CONNECTION.uploadMbps} up and ${CONNECTION.latencyMs} ms round trip, ` +
      `Chromium ${browser.version()}. Gate: the median of ${RUNS} runs within ${GATE.loadedMs} ms.`,
    '',
    '| Run | Home up (ms) | Largest paint (ms) | Loaded (ms) | Transferred (KiB) | Requests |',
    '| ---: | ---: | ---: | ---: | ---: | ---: |',
    ...runs.map((r, i) => `| ${i + 1} | ${r.homeUp} | ${r.largestPaint} | ${r.loaded} | ${r.transferredKb} | ${r.requests} |`),
    '',
    `Median: ${loaded} ms, ${loaded <= GATE.loadedMs ? 'met' : '**missed**'}. ` +
      `Heaviest files: ${runs[0].heaviest.map((f) => `${f.path} (${f.kb} KiB)`).join(', ')}.`,
    '',
  ];
  writeFileSync(join(out, 'initial-load.md'), lines.join('\n'));

  expect(loaded, 'median time to the home page and its largest paint (ms)').toBeLessThanOrEqual(GATE.loadedMs);
});
