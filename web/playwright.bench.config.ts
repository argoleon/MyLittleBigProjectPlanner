import { defineConfig, devices } from '@playwright/test';

/**
 * The front end's benchmarks and gates (`just web-bench`): the Gantt
 * (L12), the heatmap and the initial load (L17-US01), on the application
 * built for production, its API mocked by bench/*.bench.ts, measured in
 * one Chromium, one scenario after the other. Results in dist/bench/.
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
    command: `npx ng serve app --configuration production --host 127.0.0.1 --port ${PORT}`,
    url: `http://127.0.0.1:${PORT}`,
    timeout: 180_000,
    reuseExistingServer: false,
  },
});
