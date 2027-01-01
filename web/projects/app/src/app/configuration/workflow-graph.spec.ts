/**
 * Tests of the editable diagram of a workflow (P02-US01): where statuses and
 * arrows go, each gesture of the pointer and its equivalent with the
 * keyboard, the problems shown in place, and how a change is undone.
 */
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { Workflow, WorkflowPlacement, WorkflowStatus, WorkflowTransition, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { NewLink, WorkflowGraph, scrollNearEdge } from './workflow-graph';
import { NODE, layoutWorkflow, snap } from './workflow-layout';
import { undoSteps } from './workflow-undo';

const status = (id: string, en: string, more: Partial<WorkflowStatus> = {}): WorkflowStatus => ({
  id,
  key: id,
  label: en,
  labelTranslations: { en },
  portalLabel: null,
  portalLabelTranslations: {},
  category: 'todo',
  isInitial: false,
  layout: null,
  version: 1,
  ...more,
});

const transition = (id: string, en: string, fromId: string | null, toId: string, version = 1): WorkflowTransition => ({
  id,
  name: en,
  nameTranslations: { en },
  fromId,
  toId,
  rules: { conditions: { roleIds: [], groupIds: [] }, validators: [], postFunctions: [] },
  version,
});

const WORKFLOW: Workflow = {
  id: 'w1',
  key: 'standard',
  label: 'Standard',
  labelTranslations: { en: 'Standard' },
  issueTypeIds: [],
  statuses: [
    status('s1', 'To do', { isInitial: true }),
    status('s2', 'In progress', { category: 'in_progress' }),
    status('s3', 'Done', { category: 'done' }),
  ],
  transitions: [transition('x1', 'Start', 's1', 's2'), transition('x2', 'Stop', 's2', 's1'), transition('x3', 'Finish', null, 's3')],
  problems: [],
  version: 1,
};

/** The workflow with `places` by status. */
const placed = (places: Record<string, [number, number]>): Workflow => ({
  ...WORKFLOW,
  statuses: WORKFLOW.statuses.map((s) => ({ ...s, layout: places[s.id] ? { x: places[s.id][0], y: places[s.id][1] } : null })),
});

describe('layoutWorkflow with places of its own', () => {
  const at = (workflow: Workflow, id: string, moved?: Map<string, { x: number; y: number }>) => {
    const { x, y } = layoutWorkflow(workflow, moved).statuses.find((s) => s.status.id === id)!;
    return [x, y];
  };

  it('puts each status where it was put, or moved to', () => {
    const workflow = placed({ s1: [500, 300], s2: [20, 60], s3: [800, 60] });
    expect([at(workflow, 's1'), at(workflow, 's2')]).toEqual([
      [500, 300],
      [20, 60],
    ]);
    expect(at(workflow, 's1', new Map([['s1', { x: 10, y: 70 }]]))).toEqual([10, 70]);
    expect(layoutWorkflow(workflow).width).toBe(800 + NODE.width + NODE.margin);
  });

  it('lowers a computed status that would cover one put there', () => {
    const [x, y] = at(WORKFLOW, 's2');
    const workflow = placed({ s1: [x + 20, y + 10] });
    expect(at(workflow, 's2')).toEqual([x, y + NODE.height + NODE.gapY]);
  });

  it('draws arrows down, up, back and onto itself apart, and stacks the names of repeated ones', () => {
    const column = placed({ s1: [100, 60], s2: [100, 260], s3: [500, 60] });
    const path = (workflow: Workflow, id: string) => layoutWorkflow(workflow).transitions.find((t) => t.transition.id === id)!;
    expect(path(column, 'x1').path).toMatch(/^M 170 104 L 170 260$/);
    expect(path(column, 'x2').path).toContain(' C ');
    const itself = { ...column, transitions: [transition('x9', 'Again', 's1', 's1')] };
    expect(path(itself, 'x9').path).toMatch(/^M 205 104 C .* 135 104$/);
    const twice = { ...column, transitions: [transition('a', 'A', 's1', 's2'), transition('b', 'B', 's1', 's2')] };
    expect(path(twice, 'b').labelY - path(twice, 'a').labelY).toBe(24);
  });

  it('snaps to the grid, within the diagram', () => {
    expect(snap({ x: 104, y: 206 })).toEqual({ x: 100, y: 210 });
    expect(snap({ x: -30, y: -30 })).toEqual({ x: 0, y: NODE.top });
    expect(snap({ x: 9000, y: 9000 })).toEqual({ x: 5000, y: 5000 });
  });
});

describe('scrollNearEdge', () => {
  it('scrolls towards the edge the pointer is close to', () => {
    const scroller = document.createElement('div');
    scroller.getBoundingClientRect = () => new DOMRect(100, 100, 600, 300);
    expect(scrollNearEdge(scroller, { clientX: 400, clientY: 250 })).toBe(false);
    expect(scrollNearEdge(scroller, { clientX: 690, clientY: 395 })).toBe(true);
    expect([scroller.scrollLeft, scroller.scrollTop]).toEqual([10, 10]);
    expect(scrollNearEdge(scroller, { clientX: 90, clientY: 250 })).toBe(true);
    expect([scroller.scrollLeft, scroller.scrollTop]).toEqual([0, 10]);
  });
});

describe('WorkflowGraph', () => {
  interface Told {
    places: WorkflowPlacement[][];
    links: NewLink[];
    asked: string[];
  }

  async function show(workflow: Workflow = WORKFLOW, canUndo = false) {
    TestBed.configureTestingModule({ providers: [provideI18nTesting(), provideMaterialDefaults(), provideApi()] });
    const fixture: ComponentFixture<WorkflowGraph> = TestBed.createComponent(WorkflowGraph);
    fixture.componentRef.setInput('workflow', workflow);
    fixture.componentRef.setInput('canUndo', canUndo);
    const told: Told = { places: [], links: [], asked: [] };
    const graph = fixture.componentInstance;
    graph.place.subscribe((p) => told.places.push(p));
    graph.link.subscribe((l) => told.links.push(l));
    graph.addStatus.subscribe(() => told.asked.push('add status'));
    graph.editStatus.subscribe((s) => told.asked.push(`edit ${s.id}`));
    graph.removeStatus.subscribe((s) => told.asked.push(`remove ${s.id}`));
    graph.editTransition.subscribe((t) => told.asked.push(`edit ${t.id}`));
    graph.removeTransition.subscribe((t) => told.asked.push(`remove ${t.id}`));
    graph.undo.subscribe(() => told.asked.push('undo'));
    await fixture.whenStable();
    const host = fixture.nativeElement as HTMLElement;
    document.body.append(host);
    const button = (name: string) =>
      Array.from(host.querySelectorAll<HTMLButtonElement>('.canvas button')).find((b) => b.title === name)!;
    const box = (name: string) => button(name).parentElement as HTMLElement;
    const pointer = async (target: EventTarget, type: string, x: number, y: number) => {
      target.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, clientX: x, clientY: y }));
      await fixture.whenStable();
    };
    const press = async (target: EventTarget, key: string, more: KeyboardEventInit = {}) => {
      target.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...more }));
      await fixture.whenStable();
    };
    const choose = async (name: string, item: string) => {
      button(name).click();
      await fixture.whenStable();
      // The panel of the menu before may still be closing.
      Array.from(document.querySelectorAll<HTMLButtonElement>(`.mat-mdc-menu-panel .${item}`)).at(-1)!.click();
      await fixture.whenStable();
    };
    const left = (name: string) => box(name).style.left;
    return { fixture, host, told, button, box, pointer, press, choose, left };
  }

  it('names every status and transition, in buttons', async () => {
    const { host, button } = await show();
    expect(host.querySelector('.canvas')?.getAttribute('aria-label')).toBe('Diagram of Standard');
    expect(button('To do').getAttribute('aria-label')).toBe('Status To do, To do, initial');
    expect(button('In progress').getAttribute('aria-label')).toBe('Status In progress, In progress');
    expect(button('Start').getAttribute('aria-label')).toBe('Transition Start, from To do to In progress');
    expect(button('Finish').getAttribute('aria-label')).toBe('Transition Finish, from All statuses to Done');
    expect(await axeViolations(host)).toEqual([]);
  });

  it('moves a status dragged, tells every place once dropped, and does not open its menu', async () => {
    const { told, button, pointer, left } = await show();
    const before = left('In progress');
    await pointer(button('To do'), 'pointerdown', 50, 80);
    await pointer(document, 'pointermove', 150, 130);
    expect(left('To do')).toBe('120px');
    // The others stay where they were drawn.
    expect(left('In progress')).toBe(before);
    expect(told.places).toEqual([]);
    await pointer(document, 'pointerup', 150, 130);
    expect(told.places).toHaveLength(1);
    expect(told.places[0].map((p) => p.statusId).sort()).toEqual(['s1', 's2', 's3']);
    expect(told.places[0].find((p) => p.statusId === 's1')).toEqual({ statusId: 's1', x: 120, y: 100 });
    button('To do').click();
    expect(document.querySelector('.mat-mdc-menu-panel')).toBeNull();
  });

  it('leaves a status where it was when the drag is given up, or never was one', async () => {
    const { told, button, pointer, press, left } = await show();
    const before = left('To do');
    await pointer(button('To do'), 'pointerdown', 50, 80);
    await pointer(document, 'pointermove', 300, 300);
    await press(document, 'Escape');
    expect(left('To do')).toBe(before);
    await pointer(document, 'pointerup', 300, 300);
    await pointer(button('To do'), 'pointerdown', 50, 80);
    await pointer(document, 'pointermove', 52, 81);
    await pointer(document, 'pointerup', 52, 81);
    expect(told.places).toEqual([]);
  });

  it('moves a status with the arrow keys, telling its place once', async () => {
    const { told, button, press } = await show();
    await press(button('To do'), 'ArrowRight');
    await press(button('To do'), 'ArrowRight');
    await press(button('To do'), 'ArrowDown', { shiftKey: true });
    expect(told.places).toEqual([]);
    button('To do').dispatchEvent(new FocusEvent('blur'));
    expect(told.places).toHaveLength(1);
    // From (20, 50).
    expect(told.places[0].find((p) => p.statusId === 's1')).toEqual({ statusId: 's1', x: 40, y: 100 });
  });

  it('keeps what the keys moved while a former move is being saved', async () => {
    const { fixture, button, press, left } = await show();
    await press(button('To do'), 'ArrowRight');
    fixture.componentRef.setInput('workflow', { ...WORKFLOW, version: 2 });
    await fixture.whenStable();
    expect(left('To do')).toBe('30px');
    // Another workflow starts from its own places.
    fixture.componentRef.setInput('workflow', { ...WORKFLOW, id: 'w2' });
    await fixture.whenStable();
    expect(left('To do')).toBe(`${NODE.margin}px`);
  });

  it('links two statuses from the handle of one to the other, and nowhere else', async () => {
    const { told, host, box, pointer } = await show();
    const handle = box('To do').querySelector('.handle')!;
    const gap = NODE.gapX + 20;
    await pointer(handle, 'pointerdown', 160, 70);
    await pointer(document, 'pointermove', 160 + gap, 70);
    expect(box('In progress').classList.contains('target')).toBe(true);
    expect(host.querySelector('.edge.linking')).not.toBeNull();
    await pointer(document, 'pointerup', 160 + gap, 70);
    expect(told.links).toEqual([{ fromId: 's1', toId: 's2' }]);
    expect(host.querySelector('.edge.linking')).toBeNull();
    // Dropped on nothing, then on itself.
    for (const x of [200, 100]) {
      await pointer(handle, 'pointerdown', 160, 70);
      await pointer(document, 'pointermove', x, 70);
      await pointer(document, 'pointerup', x, 70);
    }
    expect(told.links).toHaveLength(1);
    expect(told.places).toEqual([]);
  });

  it('links, changes and removes from the menus too', async () => {
    const { told, host, choose } = await show();
    await choose('In progress', 'menu-link');
    expect(told.links).toEqual([{ fromId: 's2', toId: null }]);
    await choose('In progress', 'menu-edit');
    await choose('Done', 'menu-remove');
    await choose('Start', 'menu-edit');
    await choose('Finish', 'menu-remove');
    host.querySelector<HTMLButtonElement>('.new-status')!.click();
    host.querySelector<HTMLButtonElement>('.new-transition')!.click();
    expect(told.asked).toEqual(['edit s2', 'remove s3', 'edit x1', 'remove x3', 'add status']);
    expect(told.links[1]).toEqual({ fromId: null, toId: null });
  });

  it('shows a problem on its status and its transition', async () => {
    const { host, button, box } = await show({
      ...WORKFLOW,
      problems: [
        { code: 'unreachable', statusId: 's3', transitionId: null },
        { code: 'duplicate_transition', statusId: null, transitionId: 'x2' },
      ],
    });
    expect(box('Done').classList.contains('wrong')).toBe(true);
    expect(box('To do').classList.contains('wrong')).toBe(false);
    expect(button('Done').getAttribute('aria-label')).toBe('Status Done, Done, nothing leads to it');
    expect(button('Stop').getAttribute('aria-label')).toBe('Transition Stop, from In progress to To do, repeats another transition');
    expect(await axeViolations(host)).toEqual([]);
  });

  it('undoes with its button or Ctrl+Z, only when something can be', async () => {
    const { fixture, told, host, button, press } = await show();
    const undo = host.querySelector<HTMLButtonElement>('.undo')!;
    expect(undo.getAttribute('aria-disabled')).toBe('true');
    await press(button('To do'), 'z', { ctrlKey: true });
    expect(told.asked).toEqual([]);
    fixture.componentRef.setInput('canUndo', true);
    await fixture.whenStable();
    undo.click();
    await press(button('To do'), 'z', { ctrlKey: true });
    expect(told.asked).toEqual(['undo', 'undo']);
    // A move not told yet is the one undone.
    await press(button('To do'), 'ArrowRight');
    await press(button('To do'), 'z', { metaKey: true });
    expect(told.places).toHaveLength(1);
    expect(told.asked).toHaveLength(3);
  });

  it('goes back to the automatic layout once statuses were placed', async () => {
    const { fixture, told, host } = await show();
    const reset = host.querySelector<HTMLButtonElement>('.reset')!;
    expect(reset.getAttribute('aria-disabled')).toBe('true');
    fixture.componentRef.setInput('workflow', placed({ s1: [0, 60] }));
    await fixture.whenStable();
    reset.click();
    expect(told.places).toEqual([[]]);
  });
});

describe('undoSteps', () => {
  const s4 = status('s4', 'On hold');
  const x4 = transition('x4', 'Hold', 's1', 's4');

  it('removes what was added, its transitions first', () => {
    const after = { ...WORKFLOW, statuses: [...WORKFLOW.statuses, s4], transitions: [...WORKFLOW.transitions, x4] };
    expect(undoSteps({ before: WORKFLOW, after }, after)).toEqual([
      { kind: 'removeTransition', id: 'x4' },
      { kind: 'removeStatus', id: 's4' },
    ]);
  });

  it('gives the initial status back before removing the one that took its place', () => {
    const after = {
      ...WORKFLOW,
      statuses: [...WORKFLOW.statuses.map((s) => ({ ...s, isInitial: false, version: 2 })), { ...s4, isInitial: true }],
    };
    expect(undoSteps({ before: WORKFLOW, after }, after)).toEqual([
      { kind: 'saveStatus', status: WORKFLOW.statuses[0] },
      { kind: 'removeStatus', id: 's4' },
    ]);
  });

  it('puts back a transition and the places, those of others kept', () => {
    const renamed = { ...WORKFLOW, transitions: [transition('x1', 'Begin', 's1', 's2', 2), ...WORKFLOW.transitions.slice(1)] };
    expect(undoSteps({ before: WORKFLOW, after: renamed }, renamed)).toEqual([
      { kind: 'saveTransition', transition: WORKFLOW.transitions[0] },
    ]);
    const before = placed({ s1: [10, 60] });
    const after = placed({ s1: [50, 60], s2: [200, 60] });
    const current = { ...after, statuses: [...after.statuses, { ...s4, layout: { x: 400, y: 60 } }] };
    expect(undoSteps({ before, after }, current)).toEqual([
      {
        kind: 'layout',
        placements: [
          { statusId: 's1', x: 10, y: 60 },
          { statusId: 's4', x: 400, y: 60 },
        ],
      },
    ]);
  });

  it('leaves alone what someone else changed since, and what was removed', () => {
    const added = { ...WORKFLOW, statuses: [...WORKFLOW.statuses, s4] };
    const change = { before: WORKFLOW, after: added };
    // Renamed since, removed since, linked since by someone else.
    expect(undoSteps(change, { ...added, statuses: [...WORKFLOW.statuses, status('s4', 'Waiting')] })).toBeNull();
    expect(undoSteps(change, WORKFLOW)).toBeNull();
    expect(undoSteps(change, { ...added, transitions: [...added.transitions, x4] })).toBeNull();
    // Another change elsewhere does not matter.
    const elsewhere = { ...added, transitions: [...added.transitions, transition('x5', 'Redo', 's3', 's1')] };
    expect(undoSteps(change, elsewhere)).toEqual([{ kind: 'removeStatus', id: 's4' }]);
    // Moved again since.
    expect(undoSteps({ before: WORKFLOW, after: placed({ s1: [0, 60] }) }, placed({ s1: [90, 60] }))).toBeNull();
    // A removal has no way back.
    expect(undoSteps({ before: added, after: WORKFLOW }, WORKFLOW)).toBeNull();
  });
});
