/**
 * Unit tests of the sharing labels (L14-US04): the line under the page
 * title, whom a share names, the selector's groups, the candidates already
 * shared with, the icons.
 */
import { DashboardShare, DashboardSummaryView } from 'ui';

import { alreadyShared, selectorGroups, shareName, sharingLine, targetIcon } from './dashboard-sharing';

const EN: Record<string, string> = {
  'dashboards.sharing.organization': 'everyone in the organization',
  'dashboards.sharing.team': 'the {{name}} team',
  'dashboards.sharing.unknown': 'someone',
  'dashboards.sharing.of': 'Dashboard of {{owner}}',
  'dashboards.sharing.ofFormer': 'Dashboard of a former member',
  'dashboards.sharing.readOnly': 'read only',
  'dashboards.sharing.more': '{{names}} and {{count}} more',
  'dashboards.sharing.and': ' and ',
  'dashboards.sharing.with': 'shared with {{names}}',
};

function t(key: string, params: Record<string, unknown> = {}): string {
  return (EN[key] ?? key).replace(/\{\{(\w+)\}\}/g, (_, name: string) => String(params[name]));
}

const share = (target: DashboardShare['target'], name: string | null, id = name): DashboardShare => ({
  id: `s-${id}`,
  target,
  targetId: target === 'organization' ? null : id,
  name,
  role: 'viewer',
});

describe('the sharing labels', () => {
  it('name a share: the organization, a team, a group or a member', () => {
    expect(shareName(share('organization', null), t)).toBe('everyone in the organization');
    expect(shareName(share('team', 'Platform'), t)).toBe('the Platform team');
    expect(shareName(share('group', 'Steering committee'), t)).toBe('Steering committee');
    expect(shareName(share('member', 'Camille Martin'), t)).toBe('Camille Martin');
    expect(shareName(share('member', null, 'x'), t)).toBe('someone');
  });

  it('say whose dashboard it is, read only for a viewer, and whom it is shared with', () => {
    const owner = { accountId: 'lb', displayName: 'Lucas Bernard' };
    expect(sharingLine({ mine: true, owner, access: 'owner', shares: [] }, t)).toBe('');
    expect(sharingLine({ mine: true, owner, access: 'owner', shares: [share('team', 'Platform')] }, t)).toBe(
      'shared with the Platform team',
    );
    expect(
      sharingLine({ mine: true, owner, access: 'owner', shares: [share('organization', null), share('group', 'Ops')] }, t),
    ).toBe('shared with everyone in the organization and Ops');
    expect(
      sharingLine(
        { mine: false, owner, access: 'viewer', shares: [share('team', 'Platform'), share('group', 'Ops'), share('member', 'Inès'), share('member', 'Paul')] },
        t,
      ),
    ).toBe('Dashboard of Lucas Bernard · read only · shared with the Platform team, Ops and 2 more');
    expect(sharingLine({ mine: false, owner: null, access: 'editor', shares: [share('member', 'Inès')] }, t)).toBe(
      'Dashboard of a former member · shared with Inès',
    );
  });

  it('group the selector: theirs, then those shared with them, when they have both', () => {
    const item = (id: string, mine: boolean): DashboardSummaryView => ({
      id,
      name: id,
      owner: null,
      mine,
      access: mine ? 'owner' : 'viewer',
      shared: !mine,
      version: 1,
    });
    expect(selectorGroups([item('a', true), item('b', true)])).toEqual([{ labelKey: null, items: [item('a', true), item('b', true)] }]);
    expect(selectorGroups([item('s', false)])).toEqual([{ labelKey: null, items: [item('s', false)] }]);
    expect(selectorGroups([item('s', false), item('a', true)])).toEqual([
      { labelKey: 'dashboards.mine', items: [item('a', true)] },
      { labelKey: 'dashboards.sharedWithMe', items: [item('s', false)] },
    ]);
  });

  it('know the candidates already shared with, and the icon of each target', () => {
    const shares = [share('team', 'Platform', 't1'), share('member', 'Inès', 'm1')];
    expect(alreadyShared(shares, { target: 'team', id: 't1' })).toBe(true);
    expect(alreadyShared(shares, { target: 'group', id: 't1' })).toBe(false);
    expect(alreadyShared(shares, { target: 'member', id: 'm2' })).toBe(false);
    expect(['member', 'group', 'team', 'organization'].map((t) => targetIcon(t as DashboardShare['target']))).toEqual([
      'person',
      'group',
      'groups',
      'domain',
    ]);
  });
});
