/**
 * Tests of the dashboard grid (L14-US01), with the real translations:
 * gadgets in their order and sizes, dragged or moved and resized from the
 * menu, each change announced and the focus kept; read-only without the
 * handles and menus.
 *
 * L14-US02: the gadgets fed by a query drawn by kind, with a "Settings"
 * action; one whose saved filter is gone says so instead of reading it.
 *
 * L14-US03: the burndown and the mini-heatmap drawn with their board or
 * team, small when a column wide or a row high; one whose board or team is
 * gone says so.
 */
import { LiveAnnouncer } from '@angular/cdk/a11y';
import { CdkDropList } from '@angular/cdk/drag-drop';
import { provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { By } from '@angular/platform-browser';
import { provideRouter } from '@angular/router';
import { Gadget, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { DashboardGrid, GadgetMove, GadgetResize } from './dashboard-grid';

function gadget(id: string, width: number, height: number, title: string | null = null): Gadget {
  return { id, kind: id === 'x' ? 'retired_kind' : 'my_tickets', title, width, height, settings: {}, query: 'assignee = currentUser()', filter: null, filterUnavailable: false, board: null, boardUnavailable: false, team: null, teamUnavailable: false };
}

describe('the dashboard grid', () => {
  async function settle(): Promise<void> {
    for (let i = 0; i < 3; i++) {
      await new Promise((resolve) => setTimeout(resolve, 20));
      TestBed.tick();
    }
  }

  async function render(gadgets: Gadget[], editable = true) {
    TestBed.configureTestingModule({
      providers: [provideRouter([]), provideApi(), provideHttpClientTesting(), provideI18nTesting(), provideMaterialDefaults()],
    });
    const announce = vi.spyOn(TestBed.inject(LiveAnnouncer), 'announce').mockResolvedValue();
    const fixture = TestBed.createComponent(DashboardGrid);
    fixture.componentRef.setInput('gadgets', gadgets);
    fixture.componentRef.setInput('editable', editable);
    const moves: GadgetMove[] = [];
    const resizes: GadgetResize[] = [];
    const removals: number[] = [];
    const configured: number[] = [];
    fixture.componentInstance.configure.subscribe((i) => configured.push(i));
    fixture.componentInstance.moved.subscribe((m) => moves.push(m));
    fixture.componentInstance.resized.subscribe((r) => resizes.push(r));
    fixture.componentInstance.remove.subscribe((i) => removals.push(i));
    document.body.appendChild(fixture.nativeElement);
    await settle();
    const page = () => fixture.nativeElement as HTMLElement;
    // An item of a gadget's menu, opened unless it already is: its button
    // toggles it, and a closing menu stays in the page for a moment.
    const menuItem = async (index: number, selector: string) => {
      TestBed.tick();
      const button = page().querySelectorAll<HTMLElement>('.gadget-menu')[index];
      if (button.getAttribute('aria-expanded') !== 'true') button.click();
      await settle();
      expect(button.getAttribute('aria-expanded')).toBe('true');
      const panel = document.getElementById(button.getAttribute('aria-controls')!)!;
      return panel.querySelector<HTMLButtonElement>(selector)!;
    };
    const menusClosed = async () => {
      await vi.waitFor(() => {
        TestBed.tick();
        expect(document.querySelector('.mat-mdc-menu-panel')).toBeNull();
      });
      await settle();
    };
    return { fixture, page, announce, moves, resizes, removals, configured, menuItem, menusClosed };
  }

  it('lays the gadgets out in their order and sizes, titled by kind or their own title', async () => {
    const { page } = await render([gadget('a', 4, 1), gadget('b', 1, 3, 'Urgent'), gadget('x', 2, 2)]);
    const cards = Array.from(page().querySelectorAll<HTMLElement>('.gadget'));
    expect(cards.map((c) => [c.dataset['gadget'], c.style.getPropertyValue('--width'), c.style.getPropertyValue('--height')])).toEqual([
      ['a', '4', '1'],
      ['b', '1', '3'],
      ['x', '2', '2'],
    ]);
    expect(cards.map((c) => c.querySelector('h2')?.textContent)).toEqual(['My tickets', 'Urgent', 'Gadget']);
    expect(cards[2].textContent).toContain('This gadget is not available.');
    expect(cards[0].getAttribute('data-wide')).toBe('true');
    expect(cards[1].getAttribute('data-wide')).toBe('false');
    expect(page().querySelectorAll('.handle').length).toBe(3);
    expect(page().querySelector('.gadget-menu')?.getAttribute('aria-label')).toBe('Actions of the gadget My tickets');
    expect(await axeViolations(page())).toEqual([]);
  });

  it('moves a dropped gadget and announces its new place', async () => {
    const { fixture, moves, announce } = await render([gadget('a', 1, 1), gadget('b', 1, 1), gadget('c', 1, 1)]);
    const list = fixture.debugElement.query(By.directive(CdkDropList));
    list.triggerEventHandler('cdkDropListDropped', { previousIndex: 0, currentIndex: 2 });
    list.triggerEventHandler('cdkDropListDropped', { previousIndex: 1, currentIndex: 1 });
    expect(moves).toEqual([{ from: 0, to: 2 }]);
    expect(announce).toHaveBeenCalledWith('My tickets moved to position 3 of 3.');
  });

  it('moves, resizes and removes from the menu, the ends and limits disabled, the focus kept', async () => {
    const { fixture, moves, resizes, removals, announce, menuItem, menusClosed, page } = await render([gadget('a', 4, 1, 'Wide'), gadget('b', 1, 3)]);
    expect((await menuItem(0, '.move-earlier')).disabled).toBe(true);
    expect((await menuItem(0, '.wider')).disabled).toBe(true);
    expect((await menuItem(0, '.shorter')).disabled).toBe(true);
    (await menuItem(0, '.move-later')).click();
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(moves).toEqual([{ from: 0, to: 1 }]);
    expect(announce).toHaveBeenCalledWith('Wide moved to position 2 of 2.');
    // The parent applies the move; the focus comes back on the moved gadget's menu.
    fixture.componentRef.setInput('gadgets', [gadget('b', 1, 3), gadget('a', 4, 1, 'Wide')]);
    await menusClosed();
    expect(document.activeElement).toBe(page().querySelector('[data-gadget="a"] .gadget-menu'));

    expect((await menuItem(0, '.taller')).disabled).toBe(true);
    // b is 1 column wide and 3 rows high.
    expect((await menuItem(0, '.narrower')).disabled).toBe(true);
    (await menuItem(0, '.wider')).click();
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(resizes).toEqual([{ index: 0, by: { columns: 1, rows: 0 } }]);
    expect(announce).toHaveBeenCalledWith('My tickets is now 2 columns wide and 3 rows high.');
    await menusClosed();
    (await menuItem(1, '.remove')).click();
    expect(removals).toEqual([1]);
  });

  it('has neither handles nor menus when read-only', async () => {
    const { page } = await render([gadget('a', 2, 2)], false);
    expect(page().querySelector('.handle')).toBeNull();
    expect(page().querySelector('.gadget-menu')).toBeNull();
  });

  it('draws the gadgets fed by a query by kind, each with its settings; a lost filter says so', async () => {
    const counter: Gadget = { ...gadget('c', 1, 1), kind: 'counter', settings: { query: 'type = bug' }, query: 'type = bug' };
    const list: Gadget = {
      ...gadget('l', 2, 2, 'Bugs'),
      kind: 'filter_results',
      settings: { filterId: 'f1', columns: ['key'], pageSize: 5 },
      query: 'type = bug',
      filter: { id: 'f1', name: 'Bugs' },
    };
    const lost: Gadget = { ...gadget('z', 2, 2), kind: 'chart', settings: { filterId: 'f9' }, query: null, filterUnavailable: true };
    const { page, configured, menuItem } = await render([gadget('a', 1, 1), counter, list, lost]);
    const cards = Array.from(page().querySelectorAll<HTMLElement>('.gadget'));
    expect(cards.map((c) => c.querySelector('h2')?.textContent)).toEqual(['My tickets', 'Counter', 'Bugs', 'Chart']);
    const drawn = (c: HTMLElement) =>
      ['app-my-tickets-gadget', 'app-counter-gadget', 'app-filter-results-gadget', 'app-chart-gadget'].filter((tag) => c.querySelector(tag));
    expect(cards.map(drawn)).toEqual([['app-my-tickets-gadget'], ['app-counter-gadget'], ['app-filter-results-gadget'], []]);
    expect(cards[3].textContent).toContain('The saved filter of this gadget was deleted or is no longer shared with you.');
    // "My tickets" has no settings.
    expect(await menuItem(0, '.configure')).toBeNull();
    (await menuItem(3, '.configure')).click();
    expect(configured).toEqual([3]);
  });

  it('draws the burndown and the mini-heatmap with their board or team, small when narrow; a lost board or team says so', async () => {
    const burndown: Gadget = {
      ...gadget('bd', 2, 2),
      kind: 'burndown',
      settings: { boardId: 'b1' },
      query: null,
      board: { id: 'b1', name: 'Platform sprints', estimation: 'points' },
    };
    const heatmap: Gadget = {
      ...gadget('hm', 4, 1),
      kind: 'workload_heatmap',
      settings: { teamId: 't1', weeks: 6 },
      query: null,
      team: { id: 't1', name: 'Platform' },
    };
    const noBoard: Gadget = { ...gadget('nb', 2, 2), kind: 'burndown', settings: { boardId: 'b9' }, query: null, boardUnavailable: true };
    const noTeam: Gadget = { ...gadget('nt', 2, 2), kind: 'workload_heatmap', settings: { teamId: 't9', weeks: 4 }, query: null, teamUnavailable: true };
    const { fixture, page, configured, menuItem } = await render([burndown, heatmap, noBoard, noTeam]);
    const cards = Array.from(page().querySelectorAll<HTMLElement>('.gadget'));
    expect(cards.map((c) => c.querySelector('h2')?.textContent)).toEqual(['Sprint burndown', 'Team workload', 'Sprint burndown', 'Team workload']);
    const shown = fixture.debugElement;
    const burndownGadget = shown.query(By.css('app-burndown-gadget')).componentInstance;
    expect([burndownGadget.board().id, burndownGadget.compact()]).toEqual(['b1', false]);
    const heatmapGadget = shown.query(By.css('app-workload-heatmap-gadget')).componentInstance;
    expect([heatmapGadget.team().id, heatmapGadget.weeks(), heatmapGadget.compact()]).toEqual(['t1', 6, true]);
    expect(page().querySelectorAll('app-burndown-gadget, app-workload-heatmap-gadget')).toHaveLength(2);
    expect(cards[2].textContent).toContain('The board of this gadget was deleted, is no longer a Scrum board or is no longer visible to you.');
    expect(cards[3].textContent).toContain('The team of this gadget was deleted.');
    (await menuItem(2, '.configure')).click();
    expect(configured).toEqual([2]);
  });
});
