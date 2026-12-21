import { Component } from '@angular/core';

import { routePaths } from './route-paths';

@Component({ template: '' })
class Page {}

describe('routePaths', () => {
  it('lists the pages with their parents joined, without redirects or guard-only routes', () => {
    const paths = routePaths([
      { path: 'sign-in', component: Page },
      {
        path: '',
        component: Page,
        children: [
          { path: '', pathMatch: 'full', loadComponent: () => Page },
          { path: 'boards/:id', loadComponent: () => Page },
          {
            path: 'workload',
            component: Page,
            children: [
              { path: '', pathMatch: 'full', redirectTo: 'heatmap' },
              { path: 'heatmap', component: Page },
            ],
          },
          { path: 'admin', component: Page, children: [{ path: '', canActivate: [() => true], children: [] }] },
        ],
      },
      { path: '**', redirectTo: '' },
    ]);
    expect(paths).toEqual(['sign-in', '', 'boards/:id', 'workload/heatmap']);
  });

  it('lists a path declared twice once', () => {
    expect(
      routePaths([
        { path: 'nodes/:id', pathMatch: 'full', component: Page },
        { path: 'nodes/:id', component: Page, children: [{ path: 'general', component: Page }] },
      ]),
    ).toEqual(['nodes/:id', 'nodes/:id/general']);
  });
});
