/*
 * Public API Surface of ui
 */

// API client, generated from backend/openapi.json by `just generate-client`.
export * from './lib/api/generated';
export { ERROR_CODE } from './lib/api/generated/models/error-code-array';
export { PERMISSION } from './lib/api/generated/models/permission-array';
export { ISSUE_PRIORITY } from './lib/api/generated/models/issue-priority-array';
export { ISSUE_RELATION } from './lib/api/generated/models/issue-relation-array';
export * from './lib/api/api-problem';
export * from './lib/api/provide-api';
export * from './lib/api/attachment-uploader';
export * from './lib/api/realtime';

// Accessibility statement.
export * from './lib/accessibility/accessibility-statement';

// Authentication: session, route guards, sign-in page frame.
export * from './lib/auth/auth.service';
export * from './lib/auth/auth.guards';
export * from './lib/auth/auth-layout';

// Translations, language, time zone and formatting.
export * from './lib/i18n/format';
export * from './lib/i18n/locale.service';
export * from './lib/i18n/pipes';
export * from './lib/i18n/translatable';
export * from './lib/i18n/provide-i18n';
export * from './lib/i18n/translated-title.strategy';

// Theme.
export * from './lib/theming/theme.service';
export * from './lib/theming/provide-material';

// Application shell.
export * from './lib/shell/nav-item';
export * from './lib/shell/shell';
export * from './lib/shell/skip-link';
export * from './lib/shell/language-menu';
export * from './lib/shell/theme-menu';
export * from './lib/shell/help-menu';
export * from './lib/shell/tenant-switcher';
export * from './lib/shell/account-menu';

// Shared components.
export * from './lib/components/status-chip';
export * from './lib/components/segmented-progress';
export * from './lib/forms/date-range';
export * from './lib/forms/custom-fields';
export * from './lib/forms/form-errors';
export * from './lib/forms/picked-from-list';
export * from './lib/components/type-chip';
export * from './lib/icons/icon';
export * from './lib/components/member-chips';
export * from './lib/components/resource-chips';
export * from './lib/components/node-chips';
export * from './lib/components/role-chip';
export * from './lib/components/confirm-dialog';
export * from './lib/components/empty-state';
export * from './lib/components/error-state';
export * from './lib/components/loading-state';
export * from './lib/components/translatable-input';
export * from './lib/components/rich-text';
export * from './lib/components/priority';
export * from './lib/components/avatar';
export * from './lib/components/source-link';
export * from './lib/charts/burndown-chart';
export * from './lib/charts/count-chart';
export * from './lib/charts/velocity-chart';
export * from './lib/heatmap/heatmap';
export * from './lib/gantt/gantt-time';
export * from './lib/gantt/gantt-geometry';
export * from './lib/gantt/gantt-drag';
export * from './lib/gantt/gantt-connect';
export * from './lib/gantt/gantt-engine';
export * from './lib/gantt/gantt';
