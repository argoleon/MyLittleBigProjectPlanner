import { GrantCandidate } from 'ui';

import { grantBody } from './grant-dialog';

describe('grantBody', () => {
  const candidate = (kind: GrantCandidate['kind']): GrantCandidate => ({ kind, id: 'c', name: 'Someone' });

  it('grants the role to a member, a group or a service account, by its kind', () => {
    expect(grantBody(candidate('member'), 'r')).toEqual({ roleId: 'r', accountId: 'c' });
    expect(grantBody(candidate('group'), 'r')).toEqual({ roleId: 'r', groupId: 'c' });
    expect(grantBody(candidate('service_account'), 'r')).toEqual({ roleId: 'r', serviceAccountId: 'c' });
  });
});
