import { Dashboard, Gadget, GadgetPlacement } from 'ui';

/** Columns of the grid (`domain::dashboards::COLUMNS`). */
export const COLUMNS = 4;
/** Rows a gadget spans at most. */
export const MAX_HEIGHT = 3;
/** Longest dashboard name. */
export const NAME_MAX = 100;
/** Most gadgets on a dashboard. */
export const MAX_GADGETS = 30;

/** A gadget kind of the catalog, with its translation keys. */
export interface GadgetKindInfo {
  readonly kind: string;
  readonly icon: string;
  readonly titleKey: string;
  readonly descriptionKey: string;
}

/** The catalog (L14-US01: "My tickets"; the query, agile and workload gadgets follow). */
export const GADGET_CATALOG: readonly GadgetKindInfo[] = [
  {
    kind: 'my_tickets',
    icon: 'assignment_ind',
    titleKey: 'dashboards.kinds.my_tickets.title',
    descriptionKey: 'dashboards.kinds.my_tickets.description',
  },
];

/** The catalog entry of `kind`, if known. */
export function kindInfo(kind: string): GadgetKindInfo | undefined {
  return GADGET_CATALOG.find((info) => info.kind === kind);
}

/** `If-Match` of a version. */
export function ifMatch(version: number): string {
  return `"${version}"`;
}

/** The placements of `gadgets`, in their order. */
export function placements(gadgets: readonly Gadget[]): GadgetPlacement[] {
  return gadgets.map((g) => ({ id: g.id, width: g.width, height: g.height }));
}

/** Whether two layouts place the same gadgets the same way. */
export function sameLayout(a: readonly GadgetPlacement[], b: readonly GadgetPlacement[]): boolean {
  return a.length === b.length && a.every((p, i) => p.id === b[i].id && p.width === b[i].width && p.height === b[i].height);
}

/**
 * The gadgets of `saved` laid out as `local` says, while a layout is being
 * saved: those it places in its order and sizes, then any it does not know
 * (added meanwhile); those gone from `saved` are left out.
 */
export function shown(saved: readonly Gadget[], local: readonly GadgetPlacement[] | null): Gadget[] {
  if (!local) return [...saved];
  const byId = new Map(saved.map((g) => [g.id, g]));
  const placed = local.flatMap((p) => {
    const gadget = byId.get(p.id);
    return gadget ? [{ ...gadget, width: p.width, height: p.height }] : [];
  });
  const known = new Set(local.map((p) => p.id));
  return [...placed, ...saved.filter((g) => !known.has(g.id))];
}

/** `gadgets` with the one at `from` moved to `to` (clamped). */
export function moved(gadgets: readonly Gadget[], from: number, to: number): Gadget[] {
  const target = Math.max(0, Math.min(gadgets.length - 1, to));
  if (from === target || from < 0 || from >= gadgets.length) return [...gadgets];
  const next = [...gadgets];
  const [gadget] = next.splice(from, 1);
  next.splice(target, 0, gadget);
  return next;
}

/** A change of size, in columns and rows. */
export interface Resize {
  readonly columns: number;
  readonly rows: number;
}

/** `gadget` resized by `by`, within the grid. */
export function resized(gadget: Gadget, by: Resize): Gadget {
  return {
    ...gadget,
    width: Math.max(1, Math.min(COLUMNS, gadget.width + by.columns)),
    height: Math.max(1, Math.min(MAX_HEIGHT, gadget.height + by.rows)),
  };
}

/** Whether `gadget` can be resized by `by`. */
export function canResize(gadget: Gadget, by: Resize): boolean {
  const next = resized(gadget, by);
  return next.width !== gadget.width || next.height !== gadget.height;
}

/** The dashboard whose gadgets are `gadgets`. */
export function withGadgets(dashboard: Dashboard, gadgets: Gadget[]): Dashboard {
  return { ...dashboard, gadgets };
}
