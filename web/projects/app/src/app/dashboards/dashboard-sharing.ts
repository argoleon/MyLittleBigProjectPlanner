import { Dashboard, DashboardShare, DashboardShareCandidate, DashboardShareTarget, DashboardSummaryView } from 'ui';

/** Names listed in the "shared with" line before "and N more". */
export const SHARED_WITH_NAMES = 2;

/** Translates `key` with `params`. */
export type Translate = (key: string, params?: Record<string, unknown>) => string;

/** The Material Symbols icon of a share's target. */
export function targetIcon(target: DashboardShareTarget): string {
  switch (target) {
    case 'member':
      return 'person';
    case 'group':
      return 'group';
    case 'team':
      return 'groups';
    case 'organization':
      return 'domain';
  }
}

/** Whom a share names, as a phrase: "everyone in the organization", "the Platform team", a group's or member's name. */
export function shareName(share: Pick<DashboardShare, 'target' | 'name'>, t: Translate): string {
  if (share.target === 'organization') return t('dashboards.sharing.organization');
  if (share.target === 'team') return t('dashboards.sharing.team', { name: share.name ?? '' });
  return share.name ?? t('dashboards.sharing.unknown');
}

/**
 * The line under the page title (mockup 25): whose dashboard it is when
 * it is not the reader's, read only for a viewer, and whom it is shared
 * with (two names, then "and N more"). Empty for a dashboard of their own
 * shared with no one.
 */
export function sharingLine(dashboard: Pick<Dashboard, 'mine' | 'owner' | 'access' | 'shares'>, t: Translate): string {
  const parts: string[] = [];
  if (!dashboard.mine) {
    parts.push(
      dashboard.owner
        ? t('dashboards.sharing.of', { owner: dashboard.owner.displayName })
        : t('dashboards.sharing.ofFormer'),
    );
    if (dashboard.access === 'viewer') parts.push(t('dashboards.sharing.readOnly'));
  }
  if (dashboard.shares.length > 0) {
    const names = dashboard.shares.slice(0, SHARED_WITH_NAMES).map((s) => shareName(s, t));
    const rest = dashboard.shares.length - names.length;
    const listed = rest > 0 ? t('dashboards.sharing.more', { names: names.join(', '), count: rest }) : names.join(t('dashboards.sharing.and'));
    parts.push(t('dashboards.sharing.with', { names: listed }));
  }
  return parts.join(' · ');
}

/** The dashboards of the selector, theirs first then those shared with them; one group when they have only one kind. */
export function selectorGroups(
  items: readonly DashboardSummaryView[],
): { readonly labelKey: string | null; readonly items: readonly DashboardSummaryView[] }[] {
  const mine = items.filter((d) => d.mine);
  const shared = items.filter((d) => !d.mine);
  if (mine.length === 0 || shared.length === 0) return [{ labelKey: null, items }];
  return [
    { labelKey: 'dashboards.mine', items: mine },
    { labelKey: 'dashboards.sharedWithMe', items: shared },
  ];
}

/** Whether `candidate` is already among `shares`. */
export function alreadyShared(shares: readonly DashboardShare[], candidate: Pick<DashboardShareCandidate, 'target' | 'id'>): boolean {
  return shares.some((s) => s.target === candidate.target && s.targetId === candidate.id);
}
