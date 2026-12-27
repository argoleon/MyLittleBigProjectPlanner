import { defineConfig, devices } from '@playwright/test';

/**
 * Screenshots of the user guide (`just docs-screenshots`, L17-US06): the
 * production stack at E2E_BASE_URL, reached as for `just compose-e2e`
 * (E2E_HOST_RULES maps its host to Traefik). One language after the
 * other; the images go to docs/<language>/user-guide/images/.
 */
const hostRules = process.env['E2E_HOST_RULES'];

export default defineConfig({
  testDir: 'e2e/docs',
  testMatch: '*.docs.ts',
  outputDir: 'dist/docs/results',
  fullyParallel: false,
  workers: 1,
  retries: 0,
  reporter: [['list']],
  use: {
    baseURL: process.env['E2E_BASE_URL'] ?? 'https://localhost',
    // The local stack uses Traefik's self-signed certificate.
    ignoreHTTPSErrors: true,
    trace: 'retain-on-failure',
  },
  projects: [
    {
      name: 'chromium',
      use: {
        ...devices['Desktop Chrome'],
        launchOptions: hostRules ? { args: [`--host-resolver-rules=${hostRules}`] } : {},
      },
    },
  ],
});
