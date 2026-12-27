import { Route } from '@angular/router';

/**
 * The pages a router configuration shows, as full paths (parents joined by
 * `/`, without a leading slash): every route that loads a component and has
 * no child, and every parent whose empty child loads one. Redirects and
 * routes that only run guards are not pages. The accessibility sweep
 * (`web/e2e/a11y-routes.json`) is checked against it.
 */
export function routePaths(routes: Route[], parent = ''): string[] {
  const paths: string[] = [];
  for (const route of routes) {
    if (route.redirectTo !== undefined) continue;
    const path = [parent, route.path ?? ''].filter((part) => part !== '').join('/');
    const page = route.component !== undefined || route.loadComponent !== undefined;
    if (route.children?.length) {
      paths.push(...routePaths(route.children, path));
    } else if (page) {
      paths.push(path);
    }
  }
  return [...new Set(paths)];
}
