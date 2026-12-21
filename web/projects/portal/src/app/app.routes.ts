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
  // Signing in and up (L13-US04): open to whoever the portal lets in, so
  // outside the portal's page, which requires access.
  {
    path: ':slug/sign-in',
    title: 'portalAccount.signIn.pageTitle',
    loadComponent: () => import('./account/sign-in-page').then((m) => m.SignInPage),
  },
  {
    path: ':slug/sign-up',
    title: 'portalAccount.signUp.pageTitle',
    loadComponent: () => import('./account/sign-up-page').then((m) => m.SignUpPage),
  },
  {
    path: ':slug/accept-invitation',
    title: 'portalAccount.join.invitation.title',
    data: { kind: 'invitation' },
    loadComponent: () => import('./account/join-page').then((m) => m.JoinPage),
  },
  {
    path: ':slug/verify-email',
    title: 'portalAccount.join.sign_up.title',
    data: { kind: 'sign_up' },
    loadComponent: () => import('./account/join-page').then((m) => m.JoinPage),
  },
  {
    path: ':slug/magic-link',
    title: 'portalAccount.magicLink.title',
    loadComponent: () => import('./account/magic-link-page').then((m) => m.MagicLinkPage),
  },
  {
    path: ':slug/forgot-password',
    title: 'portalAccount.forgotPassword.title',
    loadComponent: () => import('./account/password-pages').then((m) => m.ForgotPasswordPage),
  },
  {
    path: ':slug/reset-password',
    title: 'portalAccount.resetPassword.title',
    loadComponent: () => import('./account/password-pages').then((m) => m.ResetPasswordPage),
  },
  // The accessibility statement (L17-US04), linked from every page.
  {
    path: ':slug/accessibility',
    title: 'accessibility.title',
    loadComponent: () => import('./accessibility/accessibility-page').then((m) => m.AccessibilityPage),
  },
  // A request sent without an account, through its emailed link (L13-US05).
  {
    path: ':slug/track',
    title: 'portalTracking.title',
    loadComponent: () => import('./tracking/tracking-page').then((m) => m.TrackingPage),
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
