/**
 * Tests of the dashboard layout helpers (L14-US01): moves and resizes within
 * the grid, layouts compared, and a local layout shown over the saved one;
 * the catalog; the weeks of a mini-heatmap and when a gadget is small
 * (L14-US03).
 */
import { Gadget } from 'ui';

import {
  COLUMNS,
  GADGET_CATALOG,
  MAX_HEIGHT,
  canResize,
  compact,
  grouping,
  heatmapRange,
  ifMatch,
  kindInfo,
  moved,
  placements,
  resized,
  sameLayout,
  searchLink,
  shown,
} from './dashboard-layout';

function gadget(id: string, width = 2, height = 2): Gadget {
  return { id, kind: 'my_tickets', title: null, width, height, settings: {}, query: null, filter: null, filterUnavailable: false, board: null, boardUnavailable: false, team: null, teamUnavailable: false };
}

const ids = (gadgets: readonly Gadget[]) => gadgets.map((g) => g.id);

describe('the dashboard layout', () => {
  it('moves a gadget within the order, clamped to its ends', () => {
    const gadgets = [gadget('a'), gadget('b'), gadget('c')];
    expect(ids(moved(gadgets, 0, 2))).toEqual(['b', 'c', 'a']);
    expect(ids(moved(gadgets, 2, 0))).toEqual(['c', 'a', 'b']);
    expect(ids(moved(gadgets, 1, 9))).toEqual(['a', 'c', 'b']);
    expect(ids(moved(gadgets, 0, -1))).toEqual(['a', 'b', 'c']);
    // Unchanged.
    expect(ids(gadgets)).toEqual(['a', 'b', 'c']);
  });

  it('resizes a gadget within the grid', () => {
    expect(resized(gadget('a', 2, 2), { columns: 1, rows: -1 })).toMatchObject({ width: 3, height: 1 });
    expect(resized(gadget('a', COLUMNS, MAX_HEIGHT), { columns: 1, rows: 1 })).toMatchObject({ width: COLUMNS, height: MAX_HEIGHT });
    expect(resized(gadget('a', 1, 1), { columns: -1, rows: -1 })).toMatchObject({ width: 1, height: 1 });
    expect(canResize(gadget('a', 1, 1), { columns: -1, rows: 0 })).toBe(false);
    expect(canResize(gadget('a', 1, 1), { columns: 0, rows: 1 })).toBe(true);
  });

  it('compares layouts by order and sizes', () => {
    const layout = placements([gadget('a', 1, 1), gadget('b', 4, 3)]);
    expect(layout).toEqual([
      { id: 'a', width: 1, height: 1 },
      { id: 'b', width: 4, height: 3 },
    ]);
    expect(sameLayout(layout, [...layout])).toBe(true);
    expect(sameLayout(layout, [layout[1], layout[0]])).toBe(false);
    expect(sameLayout(layout, [layout[0], { ...layout[1], height: 2 }])).toBe(false);
    expect(sameLayout(layout, [layout[0]])).toBe(false);
  });

  it('shows the saved gadgets in the local layout, those added after, without those gone', () => {
    const saved = [gadget('a'), gadget('b'), gadget('new')];
    const local = [
      { id: 'b', width: 4, height: 1 },
      { id: 'gone', width: 1, height: 1 },
      { id: 'a', width: 1, height: 3 },
    ];
    const result = shown(saved, local);
    expect(ids(result)).toEqual(['b', 'a', 'new']);
    expect(result[0]).toMatchObject({ width: 4, height: 1 });
    expect(shown(saved, null)).toEqual(saved);
  });

  it('reads a mini-heatmap from the Monday of this week, and calls a gadget small when a column wide or a row high', () => {
    expect(heatmapRange('2026-12-10', 4)).toEqual({ from: '2026-12-07', to: '2027-01-03' });
    expect(heatmapRange('2026-12-07', 2)).toEqual({ from: '2026-12-07', to: '2026-12-20' });
    expect(heatmapRange('2026-12-13', 12)).toEqual({ from: '2026-12-07', to: '2027-02-28' });
    expect([compact(1, 3), compact(4, 1), compact(1, 1), compact(2, 2), compact(4, 3)]).toEqual([true, true, true, false, false]);
  });

  it('knows the catalog and writes versions as ETags', () => {
    expect(GADGET_CATALOG.map((k) => k.kind)).toEqual(['my_tickets', 'filter_results', 'counter', 'chart', 'burndown', 'workload_heatmap']);
    expect(kindInfo('my_tickets')?.titleKey).toBe('dashboards.kinds.my_tickets.title');
    expect(kindInfo('burndown')?.titleKey).toBe('dashboards.kinds.burndown.title');
    expect(kindInfo('velocity')).toBeUndefined();
    expect(GADGET_CATALOG.filter((k) => k.configurable).map((k) => k.kind)).toEqual([
      'filter_results',
      'counter',
      'chart',
      'burndown',
      'workload_heatmap',
    ]);
    expect(ifMatch(3)).toBe('"3"');
  });

  it('knows how each field counts: per value, per period or per range', () => {
    expect(['status', 'assignee', 'sprint', 'late'].map((f) => grouping(f, null))).toEqual(['value', 'value', 'value', 'value']);
    expect(['created', 'due'].map((f) => grouping(f, null))).toEqual(['dated', 'dated']);
    expect(grouping('summary', null)).toBeNull();
    expect(['single_select', 'labels', 'date_time', 'number'].map((kind) => grouping('custom', kind))).toEqual([
      'value',
      'value',
      'dated',
      'numeric',
    ]);
    expect(grouping('notes', 'rich_text')).toBeNull();
  });

  it("opens a gadget's tickets in the search: its saved filter, else its query", () => {
    expect(searchLink({ filterId: 'f1' }, 'type = bug')).toEqual({ path: ['/search'], params: { filter: 'f1' } });
    expect(searchLink({ query: 'type = bug' }, 'type = bug')).toEqual({ path: ['/search'], params: { q: 'type = bug' } });
    expect(searchLink({ query: '' }, '')).toEqual({ path: ['/search'], params: {} });
  });
});
