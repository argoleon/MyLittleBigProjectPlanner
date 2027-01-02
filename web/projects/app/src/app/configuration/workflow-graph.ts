import { Component, DestroyRef, ElementRef, computed, inject, input, linkedSignal, output, signal, viewChild } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatIconModule } from '@angular/material/icon';
import { MatMenuModule } from '@angular/material/menu';
import { TranslocoPipe } from '@jsverse/transloco';
import { LocaleService, TranslatedPipe, Workflow, WorkflowPlacement, WorkflowStatus, WorkflowTransition, resolveLabel } from 'ui';

import { GRID, NODE, PlacedStatus, Point, layoutWorkflow, snap } from './workflow-layout';

/** A transition to add between two statuses; null: to choose in its dialog. */
export interface NewLink {
  readonly fromId: string | null;
  readonly toId: string | null;
}

/** What to do while the pointer moves, then when it is released or the move given up. */
interface Gesture {
  readonly move: (delta: Point) => void;
  readonly end: () => void;
  readonly cancel?: () => void;
  readonly done: () => void;
}

/** Pixels the pointer travels before a press becomes a drag. */
const DRAG_THRESHOLD = 4;
/** Close to an edge of the diagram, in pixels, a drag scrolls it, this many pixels a frame. */
const EDGE = 40;
const EDGE_SPEED = 10;
/** Arrow keys pressed in a row are saved once, this long after the last (ms). */
const KEY_DELAY = 600;
const ARROWS: Readonly<Record<string, Point>> = {
  ArrowLeft: { x: -1, y: 0 },
  ArrowRight: { x: 1, y: 0 },
  ArrowUp: { x: 0, y: -1 },
  ArrowDown: { x: 0, y: 1 },
};

let nextId = 0;

/** Scrolls `scroller` if the pointer is close to one of its edges; whether it moved. */
export function scrollNearEdge(scroller: HTMLElement, pointer: { readonly clientX: number; readonly clientY: number }): boolean {
  const { left, right, top, bottom } = scroller.getBoundingClientRect();
  const towards = (at: number, start: number, end: number) => {
    if (end <= start) return 0;
    return at < start + EDGE ? -EDGE_SPEED : at > end - EDGE ? EDGE_SPEED : 0;
  };
  const before = [scroller.scrollLeft, scroller.scrollTop];
  scroller.scrollLeft += towards(pointer.clientX, left, right);
  scroller.scrollTop += towards(pointer.clientY, top, bottom);
  return scroller.scrollLeft !== before[0] || scroller.scrollTop !== before[1];
}

/**
 * The diagram of a workflow, edited in place (P02-US01): statuses colored by
 * category, moved with the pointer or the arrow keys; transitions as named
 * arrows, drawn from the handle of a status or from its menu. Statuses and
 * transitions are buttons, whose menu edits and removes them: whatever the
 * pointer does, the keyboard does too. The diagram only says what was asked;
 * the tab saves it, in the draft that the tables below show as well.
 */
@Component({
  selector: 'app-workflow-graph',
  imports: [MatButtonModule, MatIconModule, MatMenuModule, TranslatedPipe, TranslocoPipe],
  templateUrl: './workflow-graph.html',
  styleUrl: './workflow-graph.scss',
  host: { '(keydown)': 'shortcut($event)' },
})
export class WorkflowGraph {
  private readonly locale = inject(LocaleService);
  private readonly scroller = viewChild.required<ElementRef<HTMLElement>>('scroller');

  readonly workflow = input.required<Workflow>();
  /** Whether the last change can be undone. */
  readonly canUndo = input(false);

  /** The places of every status; none: computed ones again. */
  readonly place = output<WorkflowPlacement[]>();
  readonly link = output<NewLink>();
  readonly addStatus = output<void>();
  readonly editStatus = output<WorkflowStatus>();
  readonly removeStatus = output<WorkflowStatus>();
  readonly editTransition = output<WorkflowTransition>();
  readonly removeTransition = output<WorkflowTransition>();
  readonly undo = output<void>();

  protected readonly helpId = `workflow-diagram-help-${nextId++}`;
  protected readonly width = NODE.width;
  protected readonly height = NODE.height;

  /** Whether `moved` holds moves not told yet. */
  private unsaved = false;
  private timer: ReturnType<typeof setTimeout> | undefined;
  /** Where the statuses are while one moves, until the workflow saved comes back. */
  private readonly moved = linkedSignal<Workflow, ReadonlyMap<string, Point> | null>({
    source: () => this.workflow(),
    computation: (workflow, previous) => (this.unsaved && previous?.source.id === workflow.id ? previous.value : null),
  });
  protected readonly drawing = computed(() => layoutWorkflow(this.workflow(), this.moved()));
  /** Whether a status was put somewhere by hand. */
  protected readonly placed = computed(() => this.workflow().statuses.some((s) => s.layout));
  protected readonly dragged = signal<string | null>(null);
  /** The transition being drawn from the handle of a status. */
  protected readonly linking = signal<{ readonly path: string; readonly toId: string | null } | null>(null);

  private gesture: AbortController | null = null;
  private suppressClick = false;

  constructor() {
    const host = inject<ElementRef<HTMLElement>>(ElementRef).nativeElement;
    // The click that ends a drag does not open the menu of the status.
    const swallow = (event: Event) => {
      if (!this.suppressClick) return;
      this.suppressClick = false;
      event.stopPropagation();
      event.preventDefault();
    };
    host.addEventListener('click', swallow, { capture: true });
    inject(DestroyRef).onDestroy(() => {
      clearTimeout(this.timer);
      this.gesture?.abort();
    });
  }

  /** The code of the problem this status or transition has; null: none. */
  protected problemOf(id: string): string | null {
    return this.workflow().problems.find((p) => p.statusId === id || p.transitionId === id)?.code ?? null;
  }

  protected labelOf(id: string): string {
    const status = this.workflow().statuses.find((s) => s.id === id);
    return status ? resolveLabel(status.labelTranslations, this.locale.language()) : '';
  }

  protected undoLast(): void {
    // A move not told yet is told first: it is the one undone.
    this.commit();
    this.undo.emit();
  }

  protected resetPlaces(): void {
    this.forget();
    this.place.emit([]);
  }

  protected shortcut(event: KeyboardEvent): void {
    if (event.key.toLowerCase() !== 'z' || !(event.ctrlKey || event.metaKey) || event.shiftKey || event.altKey) return;
    event.preventDefault();
    if (this.canUndo() || this.unsaved) this.undoLast();
  }

  protected startMove(event: PointerEvent, node: PlacedStatus): void {
    const id = node.status.id;
    const before = this.moved();
    this.follow(event, {
      move: (delta) => {
        this.dragged.set(id);
        this.moveTo(id, { x: node.x + delta.x, y: node.y + delta.y });
      },
      end: () => this.commit(),
      cancel: () => {
        this.forget();
        this.moved.set(before);
      },
      done: () => this.dragged.set(null),
    });
  }

  protected startLink(event: PointerEvent, node: PlacedStatus): void {
    const start = { x: node.x + NODE.width, y: node.y + NODE.height / 2 };
    let toId: string | null = null;
    this.follow(event, {
      move: (delta) => {
        const end = { x: start.x + delta.x, y: start.y + delta.y };
        const over = this.drawing().statuses.find(
          (s) => end.x >= s.x && end.x <= s.x + NODE.width && end.y >= s.y && end.y <= s.y + NODE.height,
        );
        toId = over && over.status.id !== node.status.id ? over.status.id : null;
        this.linking.set({ path: `M ${start.x} ${start.y} L ${end.x} ${end.y}`, toId });
      },
      end: () => {
        if (toId) this.link.emit({ fromId: node.status.id, toId });
      },
      done: () => this.linking.set(null),
    });
  }

  protected moveWithKeys(event: KeyboardEvent, node: PlacedStatus): void {
    const arrow = ARROWS[event.key];
    if (!arrow || event.ctrlKey || event.metaKey || event.altKey) return;
    event.preventDefault();
    const step = event.shiftKey ? GRID * 5 : GRID;
    // From where it is now: the next press may come before `node` is drawn again.
    const { x, y } = this.drawing().statuses.find((s) => s.status.id === node.status.id) ?? node;
    this.moveTo(node.status.id, { x: x + arrow.x * step, y: y + arrow.y * step });
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.commit(), KEY_DELAY);
  }

  /** Tells the places moved since the last time, if any. */
  protected commit(): void {
    if (!this.unsaved) return;
    this.forget();
    this.place.emit(this.drawing().statuses.map(({ status, x, y }) => ({ statusId: status.id, x, y })));
  }

  /** The moves made so far are told, or given up. */
  private forget(): void {
    clearTimeout(this.timer);
    this.unsaved = false;
  }

  /** Every other status stays where it is drawn: its place is kept from now on. */
  private moveTo(id: string, point: Point): void {
    const places = new Map<string, Point>(this.drawing().statuses.map(({ status, x, y }) => [status.id, { x, y }]));
    const from = places.get(id);
    const to = snap(point);
    if (from?.x === to.x && from.y === to.y) return;
    places.set(id, to);
    this.unsaved = true;
    this.moved.set(places);
  }

  /** Follows the pointer pressed by `event` until it is released; Escape gives up. */
  private follow(event: PointerEvent, gesture: Gesture): void {
    this.suppressClick = false;
    if (event.button !== 0) return;
    this.commit();
    this.gesture?.abort();
    const controller = new AbortController();
    this.gesture = controller;
    const options = { signal: controller.signal };
    const scroller = this.scroller().nativeElement;
    // In the diagram, which may scroll meanwhile.
    const at = (e: PointerEvent): Point => ({ x: e.clientX + scroller.scrollLeft, y: e.clientY + scroller.scrollTop });
    const origin = at(event);
    let started = false;
    let last = event;
    const follow = () => {
      const point = at(last);
      const delta = { x: point.x - origin.x, y: point.y - origin.y };
      started ||= Math.hypot(delta.x, delta.y) >= DRAG_THRESHOLD;
      if (started) gesture.move(delta);
    };
    const scroll = () => {
      if (controller.signal.aborted) return;
      if (started && scrollNearEdge(scroller, last)) follow();
      requestAnimationFrame(scroll);
    };
    requestAnimationFrame(scroll);
    const finish = (then?: () => void) => {
      controller.abort();
      if (started) {
        this.suppressClick = true;
        then?.();
      }
      gesture.done();
    };
    const document = scroller.ownerDocument;
    document.addEventListener(
      'pointermove',
      (e) => {
        last = e;
        follow();
      },
      options,
    );
    document.addEventListener('pointerup', () => finish(gesture.end), options);
    document.addEventListener('pointercancel', () => finish(gesture.cancel), options);
    document.addEventListener(
      'keydown',
      (e) => {
        if (e.key === 'Escape') finish(gesture.cancel);
      },
      options,
    );
  }
}
