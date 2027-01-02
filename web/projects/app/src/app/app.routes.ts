import { Routes } from '@angular/router';
import { authGuard, signedOutGuard, stageGuard } from 'ui';

import { adminHomeGuard } from './admin/admin-tabs';
import { MainLayout } from './layout/main-layout';
import { platformAdminGuard } from './platform/platform';
import { tenantAdminGuard } from './portals/portals';

/**
 * The pages before signing in, then every screen of signed-in members
 * inside the main layout; `title` is a translation key (see `TranslatedTitleStrategy`).
 */
export const routes: Routes = [
  {
    path: 'sign-in',
    title: 'auth.signIn.title',
    canActivate: [signedOutGuard],
    loadComponent: () => import('./auth/sign-in-page').then((m) => m.SignInPage),
  },
  {
    path: 'sign-in/verify',
    title: 'auth.verify.title',
    canActivate: [stageGuard('mfa_challenge')],
    loadComponent: () => import('./auth/verify-page').then((m) => m.VerifyPage),
  },
  {
    path: 'sign-in/enroll',
    title: 'auth.enroll.title',
    canActivate: [stageGuard('mfa_enrollment')],
    loadComponent: () => import('./auth/enroll-page').then((m) => m.EnrollPage),
  },
  {
    path: 'forgot-password',
    title: 'auth.forgotPassword.title',
    loadComponent: () => import('./auth/forgot-password-page').then((m) => m.ForgotPasswordPage),
  },
  {
    path: 'accept-invitation',
    title: 'auth.acceptInvitation.title',
    loadComponent: () => import('./auth/accept-invitation-page').then((m) => m.AcceptInvitationPage),
  },
  {
    path: 'reset-password',
    title: 'auth.resetPassword.title',
    loadComponent: () => import('./auth/reset-password-page').then((m) => m.ResetPasswordPage),
  },
  {
    // OAuth consent (L15-US03), the authorization endpoint of the
    // organization: signing in first keeps the request in `returnUrl`.
    path: 'oauth/authorize',
    title: 'oauth.consent.pageTitle',
    canActivate: [authGuard],
    loadComponent: () => import('./oauth/authorize-page').then((m) => m.AuthorizePage),
  },
  {
    // The accessibility statement (L17-US04), linked from every page.
    path: 'accessibility',
    title: 'accessibility.title',
    loadComponent: () => import('./accessibility/accessibility-page').then((m) => m.AccessibilityPage),
  },
  {
    path: '',
    component: MainLayout,
    canActivate: [authGuard],
    children: [
      {
        // The dashboard the member chose (L18-US03).
        path: '',
        pathMatch: 'full',
        title: 'nav.home',
        loadComponent: () => import('./home/home-page').then((m) => m.HomePage),
      },
      {
        // The dashboard viewed last, else the first (L14-US01).
        path: 'dashboards',
        pathMatch: 'full',
        title: 'nav.dashboards',
        loadComponent: () => import('./dashboards/dashboards-page').then((m) => m.DashboardsPage),
      },
      {
        path: 'dashboards/:id',
        title: 'nav.dashboards',
        loadComponent: () => import('./dashboards/dashboards-page').then((m) => m.DashboardsPage),
      },
      {
        path: 'notifications',
        title: 'notifications.title',
        loadComponent: () => import('./notifications/notifications-page').then((m) => m.NotificationsPage),
      },
      {
        // `?q=`: the query to run.
        path: 'search',
        title: 'nav.search',
        loadComponent: () => import('./search/search-page').then((m) => m.SearchPage),
      },
      {
        // `?q=`: the query to plan; `?scale=`: day, week (default), month or quarter.
        path: 'gantt',
        title: 'nav.gantt',
        loadComponent: () => import('./gantt/gantt-page').then((m) => m.GanttPage),
      },
      {
        path: 'boards',
        pathMatch: 'full',
        title: 'nav.boards',
        loadComponent: () => import('./boards/boards-page').then((m) => m.BoardsPage),
      },
      {
        // The report of a bulk action, where its notification leads.
        path: 'bulk-actions/:id',
        title: 'bulk.report.page',
        loadComponent: () => import('./bulk/bulk-action-page').then((m) => m.BulkActionPage),
      },
      {
        // An export of the member's, where its notification leads.
        path: 'exports/:id',
        title: 'exports.title',
        loadComponent: () => import('./exports/export-page').then((m) => m.ExportPage),
      },
      {
        // A Kanban board, by its id.
        path: 'boards/:id',
        title: 'nav.boards',
        loadComponent: () => import('./boards/board-page').then((m) => m.BoardPage),
      },
      {
        // Workload: its tabs, the heatmap first.
        path: 'workload',
        title: 'nav.workload',
        loadComponent: () => import('./workload/workload-page').then((m) => m.WorkloadPage),
        children: [
          { path: '', pathMatch: 'full', redirectTo: 'heatmap' },
          {
            path: 'heatmap',
            title: 'workload.heatmap.title',
            loadComponent: () => import('./workload/heatmap-page').then((m) => m.HeatmapPage),
          },
          {
            path: 'availability',
            title: 'workload.availability.tab',
            loadComponent: () => import('./workload/availability-page').then((m) => m.AvailabilityPage),
          },
          {
            path: 'resources',
            title: 'resources.title',
            loadComponent: () => import('./resources/resources-page').then((m) => m.ResourcesPage),
          },
          {
            path: 'teams',
            title: 'teams.title',
            loadComponent: () => import('./teams/teams-page').then((m) => m.TeamsPage),
          },
          {
            path: 'calendars',
            title: 'calendars.title',
            loadComponent: () => import('./calendars/calendars-page').then((m) => m.CalendarsPage),
          },
        ],
      },
      {
        // A resource, by its id.
        path: 'workload/resources/:id',
        title: 'resources.title',
        loadComponent: () => import('./resources/resource-page').then((m) => m.ResourcePage),
      },
      {
        // A team and its members, by its id.
        path: 'workload/teams/:id',
        title: 'teams.title',
        loadComponent: () => import('./teams/team-page').then((m) => m.TeamPage),
      },
      {
        // A calendar and its year, by its id.
        path: 'workload/calendars/:id',
        title: 'calendars.title',
        loadComponent: () => import('./calendars/calendar-page').then((m) => m.CalendarPage),
      },
      {
        path: 'tickets',
        title: 'nav.myTickets',
        loadComponent: () => import('./issues/my-tickets-page').then((m) => m.MyTicketsPage),
      },
      {
        // A recurring series and its occurrences (L11-US02).
        path: 'recurring-series/:id',
        title: 'recurrence.card.title',
        loadComponent: () => import('./recurrence/series-page').then((m) => m.SeriesPage),
      },
      {
        // "My time" (L10-US03): the member's time over a week.
        path: 'time',
        title: 'nav.myTime',
        loadComponent: () => import('./time/my-time-page').then((m) => m.MyTimePage),
      },
      {
        // A ticket, by its key (or a former key, or its id).
        path: 'issues/:key',
        title: 'issue.page.title',
        loadComponent: () => import('./issues/issue-page').then((m) => m.IssuePage),
      },
      {
        path: 'portfolios',
        title: 'nav.portfolios',
        loadComponent: () => import('./hierarchy/portfolios-page').then((m) => m.PortfoliosPage),
      },
      {
        path: 'portals',
        pathMatch: 'full',
        title: 'nav.portals',
        canActivate: [tenantAdminGuard],
        loadComponent: () => import('./portals/portals-page').then((m) => m.PortalsPage),
      },
      {
        path: 'portals/:id',
        canActivate: [tenantAdminGuard],
        loadComponent: () => import('./portals/portal-settings-page').then((m) => m.PortalSettingsPage),
        children: [
          { path: '', pathMatch: 'full', redirectTo: 'general' },
          {
            path: 'general',
            title: 'portals.tabs.general',
            loadComponent: () => import('./portals/portal-general-tab').then((m) => m.PortalGeneralTab),
          },
          {
            path: 'request-types',
            title: 'portals.tabs.requestTypes',
            loadComponent: () => import('./portals/portal-request-types-tab').then((m) => m.PortalRequestTypesTab),
          },
          {
            path: 'invitations',
            title: 'portals.tabs.invitations',
            loadComponent: () => import('./portals/portal-invitations-tab').then((m) => m.PortalInvitationsTab),
          },
          {
            path: 'appearance',
            title: 'portals.tabs.appearance',
            loadComponent: () => import('./portals/portal-appearance-tab').then((m) => m.PortalAppearanceTab),
          },
          {
            path: 'emails',
            title: 'portals.tabs.emails',
            loadComponent: () => import('./portals/portal-emails-tab').then((m) => m.PortalEmailsTab),
          },
        ],
      },
      {
        // The view of a node; its settings are the routes below.
        path: 'nodes/:id',
        pathMatch: 'full',
        title: 'nav.portfolios',
        loadComponent: () => import('./hierarchy/node-page').then((m) => m.NodePage),
      },
      {
        path: 'nodes/:id',
        loadComponent: () => import('./hierarchy/node-settings-page').then((m) => m.NodeSettingsPage),
        children: [
          {
            path: 'general',
            title: 'hierarchy.settings.general',
            loadComponent: () => import('./hierarchy/node-general-tab').then((m) => m.NodeGeneralTab),
          },
          {
            path: 'links',
            title: 'hierarchy.settings.links',
            loadComponent: () => import('./hierarchy/node-links-tab').then((m) => m.NodeLinksTab),
          },
          {
            path: 'configuration',
            title: 'hierarchy.settings.configuration',
            loadComponent: () => import('./hierarchy/node-configuration-tab').then((m) => m.NodeConfigurationTab),
          },
          {
            path: 'archiving',
            title: 'hierarchy.settings.archiving',
            loadComponent: () => import('./hierarchy/node-archiving-tab').then((m) => m.NodeArchivingTab),
          },
        ],
      },
      {
        path: 'platform/organizations/new',
        title: 'platform.organization.new',
        canActivate: [platformAdminGuard],
        loadComponent: () => import('./platform/organization-page').then((m) => m.OrganizationPage),
      },
      {
        path: 'platform/organizations/:id',
        title: 'platform.tabs.organizations',
        canActivate: [platformAdminGuard],
        loadComponent: () => import('./platform/organization-page').then((m) => m.OrganizationPage),
      },
      {
        path: 'platform',
        canActivate: [platformAdminGuard],
        loadComponent: () => import('./platform/platform-page').then((m) => m.PlatformPage),
        children: [
          { path: '', pathMatch: 'full', redirectTo: 'organizations' },
          {
            path: 'organizations',
            title: 'platform.tabs.organizations',
            loadComponent: () => import('./platform/organizations-tab').then((m) => m.OrganizationsTab),
          },
          {
            path: 'accounts',
            title: 'platform.tabs.accounts',
            loadComponent: () => import('./platform/accounts-tab').then((m) => m.AccountsTab),
          },
        ],
      },
      {
        path: 'account',
        title: 'account.title',
        loadComponent: () => import('./account/account-page').then((m) => m.AccountPage),
      },
      {
        // The import assistant: its own screens, out of the admin tabs.
        path: 'admin/import/new',
        title: 'imports.new',
        canActivate: [tenantAdminGuard],
        loadComponent: () => import('./imports/import-new-page').then((m) => m.ImportNewPage),
      },
      {
        path: 'admin/import/:id',
        title: 'imports.page',
        canActivate: [tenantAdminGuard],
        loadComponent: () => import('./imports/import-page').then((m) => m.ImportPage),
      },
      {
        // A project configuration (mockup 11): its own screen, out of the admin tabs.
        path: 'admin/configurations/:id',
        loadComponent: () => import('./configuration/config-page').then((m) => m.ConfigPage),
        children: [
          { path: '', pathMatch: 'full', redirectTo: 'types' },
          {
            path: 'types',
            title: 'config.sections.types.tab',
            loadComponent: () => import('./configuration/types-tab').then((m) => m.TypesTab),
          },
          {
            path: 'fields',
            title: 'config.sections.fields.tab',
            loadComponent: () => import('./configuration/fields-tab').then((m) => m.FieldsTab),
          },
          {
            path: 'workflows',
            title: 'config.sections.workflows.tab',
            loadComponent: () => import('./configuration/workflows-tab').then((m) => m.WorkflowsTab),
          },
          {
            path: 'screens',
            title: 'config.sections.screens.tab',
            loadComponent: () => import('./configuration/screens-tab').then((m) => m.ScreensTab),
          },
          {
            path: 'notifications',
            title: 'config.sections.notifications.tab',
            loadComponent: () => import('./configuration/notifications-tab').then((m) => m.NotificationsTab),
          },
          {
            path: 'automations',
            title: 'config.sections.automations.tab',
            loadComponent: () => import('./configuration/automations-tab').then((m) => m.AutomationsTab),
          },
          {
            path: 'projects',
            title: 'config.projects.tab',
            loadComponent: () => import('./configuration/config-projects-tab').then((m) => m.ConfigProjectsTab),
          },
        ],
      },
      {
        path: 'admin',
        loadComponent: () => import('./admin/admin-page').then((m) => m.AdminPage),
        children: [
          // The first tab of the member's role.
          { path: '', pathMatch: 'full', canActivate: [adminHomeGuard], children: [] },
          {
            path: 'members',
            title: 'admin.tabs.members',
            loadComponent: () => import('./admin/members-tab').then((m) => m.MembersTab),
          },
          {
            path: 'groups',
            title: 'admin.tabs.groups',
            loadComponent: () => import('./admin/groups-tab').then((m) => m.GroupsTab),
          },
          {
            path: 'service-accounts',
            title: 'admin.tabs.serviceAccounts',
            loadComponent: () => import('./admin/service-accounts-tab').then((m) => m.ServiceAccountsTab),
          },
          {
            path: 'roles',
            title: 'admin.tabs.roles',
            loadComponent: () => import('./admin/roles-tab').then((m) => m.RolesTab),
          },
          {
            path: 'authentication',
            title: 'admin.tabs.authentication',
            loadComponent: () => import('./admin/authentication-settings').then((m) => m.AuthenticationSettings),
          },
          {
            path: 'workload',
            title: 'admin.tabs.workload',
            loadComponent: () => import('./admin/workload-settings').then((m) => m.WorkloadSettingsTab),
          },
          {
            path: 'forced-overloads',
            title: 'admin.tabs.forcedOverloads',
            loadComponent: () => import('./admin/forced-overloads-tab').then((m) => m.ForcedOverloadsTab),
          },
          {
            path: 'themes',
            title: 'admin.tabs.themes',
            loadComponent: () => import('./admin/themes-tab').then((m) => m.ThemesTab),
          },
          {
            path: 'quotas',
            title: 'admin.tabs.quotas',
            loadComponent: () => import('./admin/quotas-tab').then((m) => m.QuotasTab),
          },
          {
            path: 'import',
            title: 'admin.tabs.import',
            loadComponent: () => import('./imports/imports-tab').then((m) => m.ImportsTab),
          },
          {
            path: 'sources',
            title: 'admin.tabs.sources',
            loadComponent: () => import('./sources/sources-tab').then((m) => m.SourcesTab),
          },
          {
            path: 'export',
            title: 'admin.tabs.export',
            loadComponent: () => import('./admin/export-tab').then((m) => m.ExportTab),
          },
          {
            path: 'configurations',
            title: 'admin.tabs.configurations',
            loadComponent: () => import('./configuration/configurations-tab').then((m) => m.ConfigurationsTab),
          },
        ],
      },
    ],
  },
  { path: '**', redirectTo: '' },
];
