import { Dashboard, Gadget, GadgetPlacement, addDays, mondayOf } from 'ui';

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
  /** Its settings are chosen when it is added, and can be changed. */
  readonly configurable: boolean;
}

/** The catalog (L14-US01: "My tickets"; L14-US02: the gadgets fed by a query; L14-US03: agile and workload). */
export const GADGET_CATALOG: readonly GadgetKindInfo[] = [
  {
    kind: 'my_tickets',
    icon: 'assignment_ind',
    titleKey: 'dashboards.kinds.my_tickets.title',
    descriptionKey: 'dashboards.kinds.my_tickets.description',
    configurable: false,
  },
  {
    kind: 'filter_results',
    icon: 'table_rows',
    titleKey: 'dashboards.kinds.filter_results.title',
    descriptionKey: 'dashboards.kinds.filter_results.description',
    configurable: true,
  },
  {
    kind: 'counter',
    icon: 'tag',
    titleKey: 'dashboards.kinds.counter.title',
    descriptionKey: 'dashboards.kinds.counter.description',
    configurable: true,
  },
  {
    kind: 'chart',
    icon: 'bar_chart',
    titleKey: 'dashboards.kinds.chart.title',
    descriptionKey: 'dashboards.kinds.chart.description',
    configurable: true,
  },
  {
    kind: 'burndown',
    icon: 'trending_down',
    titleKey: 'dashboards.kinds.burndown.title',
    descriptionKey: 'dashboards.kinds.burndown.description',
    configurable: true,
  },
  {
    kind: 'workload_heatmap',
    icon: 'calendar_view_week',
    titleKey: 'dashboards.kinds.workload_heatmap.title',
    descriptionKey: 'dashboards.kinds.workload_heatmap.description',
    configurable: true,
  },
];

/** The catalog entry of `kind`, if known. */
export function kindInfo(kind: string): GadgetKindInfo | undefined {
  return GADGET_CATALOG.find((info) => info.kind === kind);
}

/** Where a gadget's tickets come from: a query of its own, or a saved filter it follows. */
export interface QuerySource {
  readonly query?: string;
  readonly filterId?: string;
}

/** Settings of the filter results gadget. */
export interface ListSettings extends QuerySource {
  readonly columns: readonly string[];
  readonly pageSize: number;
}

/** What a chart counts tickets by (as `POST /search/aggregate`). */
export interface ChartGroupBy {
  readonly field: string;
  readonly period?: 'day' | 'week' | 'month';
  readonly width?: number;
}

/** Settings of the chart gadget. */
export interface ChartSettings extends QuerySource {
  readonly chart: 'bar' | 'pie';
  readonly groupBy: ChartGroupBy;
  readonly limit: number;
}

/** Settings of the burndown gadget. */
export interface BurndownSettings {
  readonly boardId: string;
}

/** Settings of the workload mini-heatmap. */
export interface HeatmapSettings {
  readonly teamId: string;
  readonly weeks: number;
}

/** Weeks a mini-heatmap shows (`domain::dashboards::HEATMAP_*_WEEKS`). */
export const HEATMAP_MIN_WEEKS = 2;
export const HEATMAP_MAX_WEEKS = 12;
export const HEATMAP_DEFAULT_WEEKS = 4;

/** The days a mini-heatmap reads: `weeks` weeks from the Monday of `today`, both included. */
export function heatmapRange(today: string, weeks: number): { from: string; to: string } {
  const from = mondayOf(today);
  return { from, to: addDays(from, weeks * 7 - 1) };
}

/**
 * Whether a gadget is drawn small (a column wide or a row high): the
 * burndown and the mini-heatmap then show their key figure.
 */
export function compact(width: number, height: number): boolean {
  return width === 1 || height === 1;
}

/** The columns a filter results gadget can show, in their order, with their header's key. */
export const LIST_COLUMNS: readonly { readonly id: string; readonly labelKey: string }[] = [
  { id: 'key', labelKey: 'search.columns.key' },
  { id: 'summary', labelKey: 'search.columns.summary' },
  { id: 'type', labelKey: 'search.columns.type' },
  { id: 'status', labelKey: 'search.columns.status' },
  { id: 'priority', labelKey: 'search.columns.priority' },
  { id: 'assignee', labelKey: 'search.columns.assignee' },
  { id: 'reporter', labelKey: 'search.columns.reporter' },
  { id: 'project', labelKey: 'search.columns.project' },
  { id: 'dueDate', labelKey: 'search.columns.due' },
  { id: 'startDate', labelKey: 'search.columns.start' },
  { id: 'createdAt', labelKey: 'search.columns.created' },
  { id: 'updatedAt', labelKey: 'search.columns.updated' },
];
/** Columns shown by default (`domain::dashboards::DEFAULT_COLUMNS`). */
export const DEFAULT_LIST_COLUMNS: readonly string[] = ['key', 'summary', 'status', 'assignee'];
/** Most columns. */
export const MAX_LIST_COLUMNS = 8;
/** Rows per page offered. */
export const PAGE_SIZES: readonly number[] = [5, 10, 20];
/** Values a chart shows before "Others". */
export const CHART_MIN_VALUES = 5;
export const CHART_MAX_VALUES = 20;
export const CHART_DEFAULT_VALUES = 10;

/** The system fields a chart can count by (`domain::query::group::system_grouping`). */
export const GROUPABLE_FIELDS: readonly string[] = [
  'status',
  'statusCategory',
  'type',
  'priority',
  'assignee',
  'reporter',
  'project',
  'sprint',
  'fixVersion',
  'late',
  'created',
  'updated',
  'due',
  'start',
];
/** Dated system fields: they count per period. */
const DATED_FIELDS = new Set(['created', 'updated', 'due', 'start']);
/** Custom field kinds a chart can count by, and how. */
const CUSTOM_GROUPING: Readonly<Record<string, 'value' | 'dated' | 'numeric'>> = {
  single_select: 'value',
  multi_select: 'value',
  cascading_select: 'value',
  user: 'value',
  group: 'value',
  checkbox: 'value',
  labels: 'value',
  date: 'dated',
  date_time: 'dated',
  number: 'numeric',
};

/**
 * How a field counts: per value, per period (dates) or per range
 * (numbers); `null` when it cannot. `kind` is a custom field's kind.
 */
export function grouping(field: string, kind: string | null): 'value' | 'dated' | 'numeric' | null {
  if (GROUPABLE_FIELDS.includes(field)) return DATED_FIELDS.has(field) ? 'dated' : 'value';
  return kind ? (CUSTOM_GROUPING[kind] ?? null) : null;
}

/** The search address of a gadget's tickets: its saved filter, else its query. */
export function searchLink(source: QuerySource, query: string | null): { path: string[]; params: Record<string, string> } {
  if (source.filterId) return { path: ['/search'], params: { filter: source.filterId } };
  return { path: ['/search'], params: query ? { q: query } : {} };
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
