/**
 * Tests of the settings of a gadget, the API mocked at the HTTP level and
 * the real translations. Fed by a query (L14-US02): a counter's query; a
 * list's saved filter, columns and page size; a chart's field, with the
 * period of dates and the width of numbers' ranges; an invalid query shown
 * at its position, nothing saved; other refusals placed on their field.
 * Agile and workload (L14-US03): a burndown's Scrum board, a mini-heatmap's
 * team and weeks, their refusals. Accessibility.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { MatDialog } from '@angular/material/dialog';
import { ApiProblem, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { GadgetSettingsDialog, GadgetSettingsDialogData, GadgetSettingsResult } from './gadget-settings-dialog';

const FILTERS = {
  items: [
    { id: 'f1', name: 'Late bugs', icon: 'bug_report', query: 'type = bug', owner: null, sharing: { all: false, groups: [] }, mine: true, canEdit: true, canDelete: true, version: 1 },
  ],
};
const NODE = { id: 'p1', key: 'PLAT', name: 'Identity platform', nodeType: 'project', archived: false };
function board(id: string, name: string, kind: 'scrum' | 'kanban') {
  return { id, node: NODE, name, kind, filter: 'project = PLAT', estimation: 'points', swimlanes: 'none', quickFilters: [], columns: [], canManage: false, canPlan: false, version: 1 };
}
const BOARDS = { items: [board('b1', 'Platform sprints', 'scrum'), board('b2', 'Platform flow', 'kanban'), board('b3', 'Support sprints', 'scrum')] };
const TEAMS = {
  items: [
    { id: 't1', name: 'Platform', nameTranslations: { en: 'Platform', fr: 'Plateforme' }, description: null, memberCount: 3, version: 1 },
    { id: 't2', name: 'Support', nameTranslations: { en: 'Support' }, description: null, memberCount: 2, version: 1 },
  ],
};
const SUGGESTIONS = {
  from: 0,
  to: 0,
  suggestions: [
    { kind: 'field', text: 'status', label: null, detail: null },
    { kind: 'field', text: 'severity', label: 'Severity', detail: 'single_select' },
    { kind: 'field', text: 'storyPoints', label: 'Story points', detail: 'number' },
    { kind: 'field', text: 'decided', label: 'Decided on', detail: 'date' },
    { kind: 'field', text: 'notes', label: 'Notes', detail: 'rich_text' },
  ],
};

describe('the settings of a gadget', () => {
  async function open(kind: string, settings: Record<string, unknown> | null = null, title: string | null = null) {
    TestBed.configureTestingModule({
      providers: [provideApi(), provideHttpClientTesting(), provideI18nTesting(), provideMaterialDefaults()],
    });
    const http = TestBed.inject(HttpTestingController);
    const saved: GadgetSettingsResult[] = [];
    let refusal: unknown = null;
    const data: GadgetSettingsDialogData = {
      kind,
      title,
      settings,
      save: async (result) => {
        saved.push(result);
        if (refusal) throw refusal;
      },
    };
    const ref = TestBed.inject(MatDialog).open(GadgetSettingsDialog, { data });
    let closed: boolean | undefined | null = null;
    ref.beforeClosed().subscribe((value) => (closed = value));
    const settle = async () => {
      for (let i = 0; i < 3; i++) {
        await new Promise((resolve) => setTimeout(resolve, 20));
        TestBed.tick();
      }
    };
    const reply = async (url: string, body: object): Promise<TestRequest> => {
      let request: TestRequest | undefined;
      for (let i = 0; i < 50 && !request; i++) {
        [request] = http.match((r) => r.url === url);
        if (!request) await new Promise((resolve) => setTimeout(resolve, 20));
      }
      if (!request) throw new Error(`no request to ${url}`);
      request.flush(body);
      await settle();
      return request;
    };
    await settle();
    // Each kind reads only what it offers.
    if (kind === 'burndown') await reply('/api/v1/boards', BOARDS);
    else if (kind === 'workload_heatmap') await reply('/api/v1/teams', TEAMS);
    else await reply('/api/v1/saved-filters', FILTERS);
    if (kind === 'chart') await reply('/api/v1/search/suggestions', SUGGESTIONS);
    const dialog = () => document.querySelector('mat-dialog-container')!;
    const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim();
    const click = async (element: Element | null | undefined) => {
      expect(element).toBeTruthy();
      (element as HTMLElement).click();
      await settle();
    };
    const type = async (input: Element | null, value: string) => {
      (input as HTMLInputElement).value = value;
      input!.dispatchEvent(new Event('input'));
      await settle();
    };
    /** Opens the select `selector` and lists its options, or picks the one labelled `label`. */
    const choose = async (selector: string, label?: string) => {
      const select = dialog().querySelector(`${selector}`)!;
      await click(select.querySelector('.mat-mdc-select-trigger'));
      const options = Array.from(document.querySelectorAll('.mat-mdc-select-panel mat-option'));
      const labels = options.map((o) => text(o));
      if (label) await click(options.find((o) => text(o) === label));
      // A multiple choice stays open: closed as the keyboard does.
      if (document.querySelector('.mat-mdc-select-panel')) {
        select.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
        await new Promise((resolve) => setTimeout(resolve, 200));
        await settle();
      }
      return labels;
    };
    const save = () => click(dialog().querySelector('button.save'));
    const refuse = (problem: unknown) => (refusal = problem);
    return { http, dialog, text, click, type, choose, save, refuse, saved, settle, closed: () => closed };
  }

  afterEach(() => {
    TestBed.inject(MatDialog).closeAll();
    TestBed.inject(HttpTestingController).match(() => true);
  });

  it('saves a counter on a query, and its title', async () => {
    const { dialog, text, type, save, saved, closed } = await open('counter');
    expect(text(dialog().querySelector('h2'))).toBe('Settings: Counter');
    // A counter has neither columns nor chart.
    expect(dialog().querySelector('.columns, .group-by')).toBeNull();
    await type(dialog().querySelector('input.title'), '  Open bugs ');
    await type(dialog().querySelector('textarea'), ' type = bug ');
    expect(await axeViolations(dialog() as HTMLElement)).toEqual([]);
    await save();
    expect(saved).toEqual([{ title: 'Open bugs', settings: { query: 'type = bug' } }]);
    expect(closed()).toBe(true);
  });

  it('saves a list following a saved filter, with its columns and page size', async () => {
    const { dialog, click, choose, save, saved } = await open('filter_results');
    await click(Array.from(dialog().querySelectorAll('mat-button-toggle button')).find((b) => b.textContent?.includes('Saved filter')));
    expect(dialog().querySelector('textarea')).toBeNull();
    expect(await choose('.filter')).toEqual(['Late bugs']);
    await choose('.filter', 'Late bugs');
    await choose('.columns', 'Priority');
    await choose('.page-size', '20');
    expect(await axeViolations(dialog() as HTMLElement)).toEqual([]);
    await save();
    expect(saved).toEqual([
      { title: null, settings: { filterId: 'f1', columns: ['key', 'summary', 'status', 'priority', 'assignee'], pageSize: 20 } },
    ]);
  });

  it('counts a chart by any groupable field, per period for dates', async () => {
    const { dialog, text, click, choose, save, saved } = await open('chart', {
      query: 'project = PLAT',
      chart: 'bar',
      groupBy: { field: 'status' },
      limit: 10,
    });
    expect((dialog().querySelector('textarea') as HTMLTextAreaElement).value).toBe('project = PLAT');
    const fields = await choose('.group-by');
    // Groupable system fields, then custom ones; long texts cannot be counted.
    expect(fields.slice(0, 4)).toEqual(['Status', 'Status category', 'Type', 'Priority']);
    expect(fields.slice(-3)).toEqual(['Severity', 'Story points', 'Decided on']);
    expect(fields).not.toContain('Notes');
    expect(dialog().querySelector('.period, .width')).toBeNull();

    await choose('.group-by', 'Created');
    expect(text(dialog().querySelector('.period'))).toBe('Week');
    await choose('.period', 'Month');
    await click(Array.from(dialog().querySelectorAll('mat-button-toggle button')).find((b) => b.textContent?.includes('Ring')));
    await save();
    expect(saved.at(-1)).toEqual({
      title: null,
      settings: { query: 'project = PLAT', chart: 'pie', groupBy: { field: 'created', period: 'month' }, limit: 10 },
    });
  });

  it('counts a chart per range of a number, of the width chosen', async () => {
    const { dialog, type, choose, save, saved } = await open('chart', {
      query: 'project = PLAT',
      chart: 'pie',
      groupBy: { field: 'created', period: 'month' },
      limit: 10,
    });
    expect(dialog().querySelector('.period')).not.toBeNull();
    await choose('.group-by', 'Story points');
    expect(dialog().querySelector('.period')).toBeNull();
    await type(dialog().querySelector('input.width'), '5');
    await type(dialog().querySelector('input.limit'), '15');
    await save();
    expect(saved.at(-1)?.settings).toEqual({ query: 'project = PLAT', chart: 'pie', groupBy: { field: 'storyPoints', width: 5 }, limit: 15 });
  });

  it('shows an invalid query at its position and stays open, nothing saved', async () => {
    const { dialog, text, type, save, refuse, closed } = await open('counter');
    await type(dialog().querySelector('textarea'), 'status =');
    refuse(
      new ApiProblem(400, 'query.invalid', 'The query cannot be run', null, [], {
        reason: 'syntax',
        position: 8,
        length: 0,
        expected: ['a value'],
        found: null,
      }),
    );
    await save();
    const alert = dialog().querySelector('#gadget-query-error[role="alert"]');
    expect(text(alert?.querySelector('.reason'))).toBe('Character 9: expected a value, found the end of the query.');
    expect(dialog().querySelector('textarea')?.getAttribute('aria-describedby')).toBe('gadget-query-error');
    expect(dialog().querySelector('textarea')?.getAttribute('aria-invalid')).toBe('true');
    expect(closed()).toBeNull();
    expect(await axeViolations(dialog() as HTMLElement)).toEqual([]);
  });

  it('places the other refusals on their field', async () => {
    const { dialog, text, choose, save, refuse, closed } = await open('chart', { query: '', chart: 'bar', groupBy: { field: 'status' }, limit: 10 });
    await choose('.group-by', 'Severity');
    refuse(
      new ApiProblem(400, 'validation_failed', 'Invalid', null, [
        { field: 'settings.groupBy.field', code: 'not_groupable' },
        { field: 'settings.limit', code: 'out_of_range' },
      ]),
    );
    await save();
    expect(text(dialog().querySelector('.group-by')?.closest('mat-form-field')?.querySelector('mat-error'))).toBe(
      'Tickets cannot be counted by this field.',
    );
    expect(dialog().querySelector('input.limit')?.closest('mat-form-field')?.querySelector('mat-error')).not.toBeNull();
    expect(dialog().querySelector('p.error')).toBeNull();
    expect(closed()).toBeNull();
  });

  it("saves a burndown's Scrum board, picked among those the member sees", async () => {
    const { dialog, text, choose, save, saved, closed } = await open('burndown');
    expect(text(dialog().querySelector('h2'))).toBe('Settings: Sprint burndown');
    // No tickets to choose: neither query nor saved filter.
    expect(dialog().querySelector('app-query-editor, .source, .team')).toBeNull();
    expect(await choose('.board', 'Support sprints · Identity platform')).toEqual([
      'Platform sprints · Identity platform',
      'Support sprints · Identity platform',
    ]);
    expect(await axeViolations(dialog() as HTMLElement)).toEqual([]);
    await save();
    expect(saved).toEqual([{ title: null, settings: { boardId: 'b3' } }]);
    expect(closed()).toBe(true);
  });

  it("changes a mini-heatmap's team and weeks, from 2 to 12, and places their refusals", async () => {
    const { dialog, text, choose, save, refuse, saved, closed } = await open('workload_heatmap', { teamId: 't1', weeks: 4 }, 'Load');
    expect(text(dialog().querySelector('.team .mat-mdc-select-value'))).toBe('Platform');
    expect(text(dialog().querySelector('.weeks .mat-mdc-select-value'))).toBe('4 weeks');
    expect(await choose('.team', 'Support')).toEqual(['Platform', 'Support']);
    const weeks = await choose('.weeks', '8 weeks');
    expect([weeks.length, weeks[0], weeks[weeks.length - 1]]).toEqual([11, '2 weeks', '12 weeks']);
    expect(await axeViolations(dialog() as HTMLElement)).toEqual([]);
    refuse(
      new ApiProblem(400, 'validation_failed', 'Invalid', null, [
        { field: 'settings.teamId', code: 'not_found' },
        { field: 'settings.weeks', code: 'out_of_range' },
      ]),
    );
    await save();
    expect(saved).toEqual([{ title: 'Load', settings: { teamId: 't2', weeks: 8 } }]);
    expect(text(dialog().querySelector('.team')?.closest('mat-form-field')?.querySelector('mat-error'))).toBe('Not found.');
    expect(text(dialog().querySelector('.weeks')?.closest('mat-form-field')?.querySelector('mat-error'))).toBe(
      'The value is out of the allowed range.',
    );
    expect(closed()).toBeNull();
  });

  it("tells a burndown's board is not a Scrum board", async () => {
    const { dialog, text, save, refuse } = await open('burndown', { boardId: 'b2' });
    refuse(new ApiProblem(400, 'validation_failed', 'Invalid', null, [{ field: 'settings.boardId', code: 'not_scrum' }]));
    await save();
    expect(text(dialog().querySelector('.board')?.closest('mat-form-field')?.querySelector('mat-error'))).toBe(
      'This board is not a Scrum board.',
    );
  });
});
