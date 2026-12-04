import { defineConfig, devices } from '@playwright/test';

/**
 * The Gantt rendering benchmark (L12-US01, `just gantt-bench`): the
 * benchmark page (projects/gantt-bench, never shipped) built for
 * production, measured by bench/gantt.bench.ts in one Chromium, one
 * scenario after the other. Results in dist/bench/.
 */
const PORT = 4310;

export default defineConfig({
  testDir: 'bench',
  testMatch: '*.bench.ts',
  outputDir: 'dist/bench/results',
  fullyParallel: false,
  workers: 1,
  retries: 0,
  timeout: 180_000,
  reporter: [['list']],
  use: {
    baseURL: `http://127.0.0.1:${PORT}`,
    viewport: { width: 1600, height: 900 },
  },
  projects: [
    {
      name: 'chromium',
      use: { ...devices['Desktop Chrome'], viewport: { width: 1600, height: 900 } },
    },
  ],
  webServer: {
    command: `npx ng serve gantt-bench --configuration production --host 127.0.0.1 --port ${PORT}`,
    url: `http://127.0.0.1:${PORT}`,
    timeout: 180_000,
    reuseExistingServer: false,
  },
});
