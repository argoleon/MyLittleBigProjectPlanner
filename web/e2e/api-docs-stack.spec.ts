/**
 * The interactive API documentation on the production stack, nothing mocked
 * (L15-US07): Swagger UI served by the API loads the current contract and
 * shows its operations, every request it makes going to the stack itself
 * (no CDN, GDPR) and none refused by its Content-Security-Policy.
 *
 * Runs with `just compose-e2e` only.
 */
import { expect, test } from '@playwright/test';

test.skip(!process.env['E2E_BASE_URL'], 'needs the compose stack (just compose-e2e)');

test('the API documentation loads the contract from the stack only', async ({ page, baseURL }) => {
  const origin = new URL(baseURL!).origin;
  const requested: string[] = [];
  const refused: string[] = [];
  page.on('request', (request) => {
    if (!request.url().startsWith('data:')) requested.push(request.url());
  });
  page.on('console', (message) => {
    if (message.type() === 'error' && /Content Security Policy|Refused to/i.test(message.text())) {
      refused.push(message.text());
    }
  });

  await page.goto('/api/v1/docs/');
  await expect(page.locator('.swagger-ui .info .title')).toContainText('My Little Big Project Planner API');
  // Operations of the contract, with their ids (displayOperationId).
  await expect(page.locator('.opblock-summary-operation-id', { hasText: /^searchWithQuery$/ })).toBeVisible();
  await expect(page.locator('.opblock-summary-operation-id', { hasText: /^getTenantQuotas$/ })).toBeVisible();

  expect(requested.some((url) => url.endsWith('/api/v1/openapi.json'))).toBe(true);
  expect(requested.filter((url) => !url.startsWith(origin))).toEqual([]);
  expect(refused).toEqual([]);
});
