import { Routes } from '@angular/router';

/**
 * `title` is a translation key (see `TranslatedTitleStrategy`). The pages
 * of a portal take its slug from the parent route: the router passes
 * parameters down (`paramsInheritanceStrategy: 'always'` in the app config).
 */
export const routes: Routes = [
  {
    path: '',
    pathMatch: 'full',
    title: 'page.portalHome.title',
    loadComponent: () => import('./home/home-page').then((m) => m.HomePage),
  },
  {
    path: ':slug',
    loadComponent: () => import('./site/portal-site-page').then((m) => m.PortalSitePage),
    children: [
      {
        path: '',
        pathMatch: 'full',
        title: 'portalSite.title',
        loadComponent: () => import('./site/portal-home').then((m) => m.PortalHome),
      },
      {
        path: 'new/:requestTypeId',
        title: 'portalRequest.new.title',
        loadComponent: () => import('./requests/request-form-page').then((m) => m.RequestFormPage),
      },
      {
        path: 'requests',
        title: 'portalRequests.title',
        loadComponent: () => import('./requests/my-requests-page').then((m) => m.MyRequestsPage),
      },
      {
        path: 'requests/:key',
        title: 'portalRequest.title',
        loadComponent: () => import('./requests/request-page').then((m) => m.RequestPage),
      },
      { path: '**', redirectTo: '' },
    ],
  },
  { path: '**', redirectTo: '' },
];
