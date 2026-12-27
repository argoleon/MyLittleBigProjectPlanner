/**
 * Every page of the portal is swept by axe-core in both themes and
 * languages (L17-US04): a route missing from web/e2e/a11y-routes.json, or
 * listed there but gone, fails here.
 */
import { routePaths } from 'ui/testing';

import sweep from '../../../../e2e/a11y-routes.json';
import { routes } from './app.routes';

describe('routes', () => {
  it('are all in the accessibility sweep, and the sweep has no route that is gone', () => {
    const swept = [...sweep.portal.map((entry) => entry.path), ...Object.keys(sweep.elsewhere.portal)];
    expect([...swept].sort()).toEqual(routePaths(routes).sort());
  });
});
