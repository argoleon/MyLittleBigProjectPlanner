/**
 * Every page of the application is swept by axe-core in both themes and
 * languages (L17-US04): a route missing from web/e2e/a11y-routes.json, or
 * listed there but gone, fails here.
 */
import { routePaths } from 'ui/testing';

import sweep from '../../../../e2e/a11y-routes.json';
import { routes } from './app.routes';

describe('routes', () => {
  it('are all in the accessibility sweep, and the sweep has no route that is gone', () => {
    const swept = [...sweep.app.map((entry) => entry.path), ...Object.keys(sweep.elsewhere.app)];
    expect([...swept].sort()).toEqual(routePaths(routes).sort());
  });
});

describe('the accessibility statement', () => {
  it('is open to anyone, signed in or not', () => {
    const route = routes.find((r) => r.path === 'accessibility');
    expect(route?.loadComponent).toBeDefined();
    expect(route?.canActivate).toBeUndefined();
  });
});
