import { addDays, defaultExpiry } from './api-token-dialog';

describe('addDays', () => {
  it('moves a local date across months, years and DST changes', () => {
    expect(addDays('2026-12-11', 30)).toBe('2027-01-10');
    expect(addDays('2027-03-20', 10)).toBe('2027-03-30');
    expect(addDays('2027-10-25', 7)).toBe('2027-11-01');
    expect(addDays('2028-02-28', 1)).toBe('2028-02-29');
  });
});

describe('defaultExpiry', () => {
  it('proposes 30 days ahead, within the organization’s maximum', () => {
    expect(defaultExpiry({ today: '2026-12-11', latestExpiry: '2027-12-11' })).toBe('2027-01-10');
    expect(defaultExpiry({ today: '2026-12-11', latestExpiry: '2026-12-18' })).toBe('2026-12-18');
  });
});
