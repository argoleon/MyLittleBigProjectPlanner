import { Routes } from '@angular/router';

/** `title` is a translation key (see `TranslatedTitleStrategy`). */
export const routes: Routes = [
  {
    path: '',
    pathMatch: 'full',
    title: 'page.portalHome.title',
    loadComponent: () => import('./home/home-page').then((m) => m.HomePage),
  },
  {
    path: ':slug',
    title: 'app.portalName',
    loadComponent: () => import('./site/portal-site-page').then((m) => m.PortalSitePage),
  },
  { path: '**', redirectTo: '' },
];
