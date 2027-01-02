import { StatusCategory, Workflow, WorkflowCategory, WorkflowStatus, WorkflowTransition } from 'ui';

/**
 * Size of a status box, the gaps between them and the margins, in pixels;
 * `top` leaves room for the arrows from any status. Computed places fall on
 * the grid.
 */
export const NODE = { width: 140, height: 44, gapX: 130, gapY: 56, margin: 20, top: 50 } as const;

/** The step of the diagram's grid: statuses are placed on it. */
export const GRID = 10;
/** Farthest place the API accepts. */
const MAX = 5000;
/** Height of the name of a transition: those between the same statuses stack. */
const LABEL = 24;

/** A place on the diagram: the top left corner of a status. */
export interface Point {
  readonly x: number;
  readonly y: number;
}

/** A status placed in the graph. */
export interface PlacedStatus {
  readonly status: WorkflowStatus;
  readonly x: number;
  readonly y: number;
  /** The chip category it is drawn with. */
  readonly category: StatusCategory;
  /** Out of reach from the initial status, or only from any status: dashed. */
  readonly apart: boolean;
}

/** A transition drawn between two placed statuses, or from any status. */
export interface PlacedTransition {
  readonly transition: WorkflowTransition;
  /** The path of its arrow. */
  readonly path: string;
  /** Where its name goes: its center, or its left end for one from any status. */
  readonly labelX: number;
  readonly labelY: number;
  readonly fromAny: boolean;
}

/** The diagram of a workflow: its size and what is drawn in it. */
export interface WorkflowDrawing {
  readonly width: number;
  readonly height: number;
  readonly statuses: readonly PlacedStatus[];
  readonly transitions: readonly PlacedTransition[];
}

/** The chip category of an API category. */
export function chipCategory(category: WorkflowCategory): StatusCategory {
  return category === 'in_progress' ? 'progress' : category;
}

/** `point` on the grid, low enough for the arrows from any status to fit above it. */
export function snap(point: Point): Point {
  const on = (value: number, min: number) => Math.min(MAX, Math.max(min, Math.round(value / GRID) * GRID));
  return { x: on(point.x, 0), y: on(point.y, NODE.top) };
}

/**
 * Draws `workflow`: each status where it was put (`layout`, or `moved` while
 * it is being moved), the others at a computed place, lowered until they
 * cover no other.
 */
export function layoutWorkflow(
  workflow: Pick<Workflow, 'statuses' | 'transitions'>,
  moved: ReadonlyMap<string, Point> | null = null,
): WorkflowDrawing {
  const chosen = new Map<string, Point>();
  for (const status of workflow.statuses) {
    const point = moved?.get(status.id) ?? status.layout;
    if (point) chosen.set(status.id, point);
  }
  const taken = [...chosen.values()];
  const placed = automaticPlaces(workflow).map((node): PlacedStatus => {
    const own = chosen.get(node.status.id);
    if (own) return { ...node, x: own.x, y: own.y };
    if (chosen.size === 0) return node;
    let y = node.y;
    while (taken.some((t) => Math.abs(t.x - node.x) < NODE.width && Math.abs(t.y - y) < NODE.height)) {
      y += NODE.height + NODE.gapY;
    }
    taken.push({ x: node.x, y });
    return { ...node, y };
  });
  const width = Math.max(...placed.map((p) => p.x + NODE.width), NODE.width) + NODE.margin;
  const height = Math.max(...placed.map((p) => p.y + NODE.height), NODE.height) + NODE.margin + NODE.gapY / 2;
  return { width, height, statuses: placed, transitions: arrows(workflow.transitions, placed) };
}

/**
 * Places the statuses in columns by their distance from the initial status,
 * following the transitions from one status to another (mockup 11: To do, In
 * progress, In review, Done). The statuses reached only from any status, or
 * not at all, go on a row below.
 */
function automaticPlaces({ statuses, transitions }: Pick<Workflow, 'statuses' | 'transitions'>): PlacedStatus[] {
  const column = new Map<string, number>();
  const initial = statuses.find((s) => s.isInitial);
  if (initial) {
    column.set(initial.id, 0);
    const queue = [initial.id];
    while (queue.length > 0) {
      const current = queue.shift()!;
      for (const t of transitions) {
        if (t.fromId === current && !column.has(t.toId)) {
          column.set(t.toId, column.get(current)! + 1);
          queue.push(t.toId);
        }
      }
    }
  }
  const rows = new Map<number, number>();
  const step = NODE.width + NODE.gapX;
  const rowStep = NODE.height + NODE.gapY;
  const main: PlacedStatus[] = [];
  for (const status of statuses) {
    const col = column.get(status.id);
    if (col === undefined) continue;
    const row = rows.get(col) ?? 0;
    rows.set(col, row + 1);
    main.push({ status, x: NODE.margin + col * step, y: NODE.top + row * rowStep, category: chipCategory(status.category), apart: false });
  }
  const mainRows = Math.max(1, ...rows.values());
  const apartY = NODE.top + mainRows * rowStep + NODE.top;
  const apart = statuses
    .filter((s) => !column.has(s.id))
    .map((status, i) => ({ status, x: NODE.margin + i * step, y: apartY, category: chipCategory(status.category), apart: true }));
  return [...main, ...apart];
}

/**
 * The arrows between the statuses `placed`: straight to the right and down,
 * curved under both boxes to the left and on their right going up, so that a
 * transition and its way back stay apart. Those from any status come from
 * above their target.
 */
function arrows(transitions: readonly WorkflowTransition[], placed: readonly PlacedStatus[]): PlacedTransition[] {
  const at = new Map(placed.map((p) => [p.status.id, p]));
  const repeated = new Map<string, number>();
  const drawn: PlacedTransition[] = [];
  for (const transition of transitions) {
    const to = at.get(transition.toId);
    const from = transition.fromId === null ? null : at.get(transition.fromId);
    if (!to || from === undefined) continue;
    const pair = `${transition.fromId}>${transition.toId}`;
    const rank = repeated.get(pair) ?? 0;
    repeated.set(pair, rank + 1);
    const arrow = from ? between(from, to) : fromAny(to);
    drawn.push({ transition, ...arrow, labelY: arrow.labelY + rank * LABEL, fromAny: from === null });
  }
  return drawn;
}

type Arrow = Pick<PlacedTransition, 'path' | 'labelX' | 'labelY'>;

function fromAny(to: Point): Arrow {
  const x = to.x + NODE.width / 2;
  const top = Math.max(0, to.y - NODE.top + 8);
  return { path: `M ${x} ${top} L ${x} ${to.y}`, labelX: x + 6, labelY: top + LABEL / 2 };
}

function between(from: Point, to: Point): Arrow {
  const right = from.x + NODE.width;
  const middle = { from: from.y + NODE.height / 2, to: to.y + NODE.height / 2 };
  if (to.x >= right) {
    return {
      path: `M ${right} ${middle.from} L ${to.x} ${middle.to}`,
      labelX: (right + to.x) / 2,
      labelY: (middle.from + middle.to) / 2 - LABEL / 2 - 2,
    };
  }
  const center = { from: from.x + NODE.width / 2, to: to.x + NODE.width / 2 };
  const sameColumn = Math.abs(from.x - to.x) < NODE.width;
  if (sameColumn && to.y >= from.y + NODE.height) {
    const bottom = from.y + NODE.height;
    return {
      path: `M ${center.from} ${bottom} L ${center.to} ${to.y}`,
      labelX: (center.from + center.to) / 2,
      labelY: (bottom + to.y) / 2,
    };
  }
  if (sameColumn && to.y + NODE.height <= from.y) {
    const beside = Math.max(right, to.x + NODE.width) + NODE.margin * 2;
    return {
      path: `M ${right} ${middle.from} C ${beside} ${middle.from} ${beside} ${middle.to} ${to.x + NODE.width} ${middle.to}`,
      labelX: beside - NODE.margin / 2,
      labelY: (middle.from + middle.to) / 2,
    };
  }
  // To the left, or onto itself: under both boxes.
  const spread = from.x === to.x && from.y === to.y ? NODE.width / 4 : 0;
  const bottom = { from: from.y + NODE.height, to: to.y + NODE.height };
  const below = Math.max(bottom.from, bottom.to) + NODE.gapY / 2;
  return {
    path: `M ${center.from + spread} ${bottom.from} C ${center.from + spread} ${below} ${center.to - spread} ${below} ${center.to - spread} ${bottom.to}`,
    labelX: (center.from + center.to) / 2,
    labelY: below,
  };
}
