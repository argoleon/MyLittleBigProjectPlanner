import {
  GANTT_SCALES,
  Gantt,
  GanttDrag,
  GanttLink,
  GanttRow,
  GanttScale,
  GanttTicket,
  IssuePerson,
  IssueStatusRef,
  IssueTypeRef,
  dayOf,
  isoOf,
} from 'ui';

/** A line of the Gantt's table part, beside its row of the timeline. */
export interface GanttLine {
  readonly kind: 'group' | 'task' | 'milestone';
  /** The project's or the ticket's id. */
  readonly id: string;
  readonly key: string;
  /** The project's name, or the ticket's summary. */
  readonly title: string;
  readonly start: string | null;
  readonly end: string | null;
  /** How far it is, in percent. */
  readonly progress: number;
  /** A ticket's. */
  readonly assignee: IssuePerson | null;
  readonly type: IssueTypeRef | null;
  readonly status: IssueStatusRef | null;
  /** A ticket's version, for `If-Match` (0 for a project). */
  readonly version: number;
  /** A ticket's assignments: a move may take them along. */
  readonly assignmentCount: number;
  /** The reader may reschedule it (L12-US03). */
  readonly editable: boolean;
}

/** A dependency not met (L12-US04): its successor starts before the predecessor and the lag let it. */
export interface GanttViolation {
  readonly id: string;
  readonly predecessor: GanttLine;
  readonly successor: GanttLine;
  /** The lag, in working days. */
  readonly lag: number;
  /** The successor's start, and the first day it may start. */
  readonly start: string;
  readonly earliest: string;
}

/** A dependency between two lines shown, by their indexes (L12-US05: its menu and the table view). */
export interface GanttChartDependency {
  /** The link's id. */
  readonly id: string;
  readonly from: number;
  readonly to: number;
  readonly lag: number;
  readonly earliest: string | null;
  readonly violated: boolean;
}

/** The Gantt's lines, the timeline's rows (one each), the dependencies between them and those not met. */
export interface GanttChart {
  readonly lines: readonly GanttLine[];
  readonly rows: readonly GanttRow[];
  readonly links: readonly GanttLink[];
  readonly dependencies: readonly GanttChartDependency[];
  readonly violations: readonly GanttViolation[];
}

/** What a real-time signal names: a ticket, and its project. */
export interface GanttSignal {
  readonly issueId?: string | null;
  readonly projectId?: string | null;
}

/**
 * Whether a real-time signal concerns `gantt` (L12-US06): one of its
 * tickets (rescheduled, linked, moved away, deleted…), or a ticket of one
 * of its projects (created there, moved in…).
 */
export function concernsGantt(gantt: Gantt, signal: GanttSignal): boolean {
  return (
    (!!signal.issueId && gantt.rows.some((row) => row.id === signal.issueId)) ||
    (!!signal.projectId && gantt.projects.some((project) => project.id === signal.projectId))
  );
}

/** The dependencies of line `index`: those it waits for, and those waiting for it. */
export function dependenciesOf(
  chart: GanttChart,
  index: number,
): { readonly predecessors: readonly GanttChartDependency[]; readonly successors: readonly GanttChartDependency[] } {
  return {
    predecessors: chart.dependencies.filter((dependency) => dependency.to === index),
    successors: chart.dependencies.filter((dependency) => dependency.from === index),
  };
}

const day = (iso: string | null) => (iso ? dayOf(iso) : null);

/**
 * The chart of `gantt`: each project's summary, then its tickets (a
 * milestone on its one day), the dependencies between rows shown, the
 * violated ones in their color and listed.
 */
export function ganttChart(gantt: Gantt): GanttChart {
  const lines: GanttLine[] = [];
  const rows: GanttRow[] = [];
  const index = new Map<string, number>();
  const tickets = new Map<string, GanttTicket[]>();
  for (const ticket of gantt.rows) {
    const list = tickets.get(ticket.projectId);
    if (list) list.push(ticket);
    else tickets.set(ticket.projectId, [ticket]);
  }
  for (const project of gantt.projects) {
    lines.push({
      kind: 'group',
      id: project.id,
      key: project.key,
      title: project.name,
      start: project.start,
      end: project.end,
      progress: project.progress,
      assignee: null,
      type: null,
      status: null,
      version: 0,
      assignmentCount: 0,
      editable: false,
    });
    rows.push({ kind: 'group', start: day(project.start), end: day(project.end), progress: project.progress / 100 });
    for (const ticket of tickets.get(project.id) ?? []) {
      index.set(ticket.id, rows.length);
      const kind = ticket.milestone ? 'milestone' : 'task';
      lines.push({
        kind,
        id: ticket.id,
        key: ticket.key,
        title: ticket.summary,
        start: ticket.startDate,
        end: ticket.dueDate,
        progress: ticket.progress,
        assignee: ticket.assignee,
        type: ticket.type,
        status: ticket.status,
        version: ticket.version,
        assignmentCount: ticket.assignmentCount,
        editable: project.canEdit,
      });
      const editable = project.canEdit;
      if (kind === 'milestone') {
        // One day: either of its dates.
        const on = day(ticket.dueDate ?? ticket.startDate);
        rows.push({ kind, start: on, end: on, editable });
      } else {
        rows.push({ kind, start: day(ticket.startDate), end: day(ticket.dueDate), progress: ticket.progress / 100, editable });
      }
    }
  }
  const links: GanttLink[] = [];
  const dependencies: GanttChartDependency[] = [];
  const violations: GanttViolation[] = [];
  for (const dependency of gantt.dependencies) {
    const from = index.get(dependency.predecessorId);
    const to = index.get(dependency.successorId);
    if (from === undefined || to === undefined) continue;
    links.push({ from, to, violated: dependency.violated });
    dependencies.push({
      id: dependency.id,
      from,
      to,
      lag: dependency.lagDays,
      earliest: dependency.earliestStart,
      violated: dependency.violated,
    });
    const successor = lines[to];
    const start = successor.start ?? successor.end;
    if (dependency.violated && start && dependency.earliestStart) {
      violations.push({
        id: dependency.id,
        predecessor: lines[from],
        successor,
        lag: dependency.lagDays,
        start,
        earliest: dependency.earliestStart,
      });
    }
  }
  return { lines, rows, links, dependencies, violations };
}

/** A ticket's new dates, as the API takes them, from a drag on the timeline. */
export interface NewDates {
  readonly startDate: string | null;
  readonly dueDate: string | null;
}

/**
 * The dates `drag` gives `line`: a milestone keeps one day, both its
 * dates on it; a ticket's dates it had, moved or resized.
 */
export function datesOf(line: GanttLine, drag: GanttDrag): NewDates {
  const iso = (value: number | null) => (value === null ? null : isoOf(value));
  if (line.kind === 'milestone') {
    const on = iso(drag.to.start ?? drag.to.end);
    return { startDate: line.start === null ? null : on, dueDate: line.end === null ? null : on };
  }
  return { startDate: iso(drag.to.start), dueDate: iso(drag.to.end) };
}

/**
 * `gantt` with the ticket `id` at its new dates and version, its project's
 * summary spanning its tickets again: the chart follows a save without
 * loading again.
 */
export function withTicket(gantt: Gantt, id: string, dates: NewDates, version: number): Gantt {
  const ticket = gantt.rows.find((row) => row.id === id);
  if (!ticket) return gantt;
  const rows = gantt.rows.map((row) => (row.id === id ? { ...row, ...dates, version } : row));
  const own = rows.filter((row) => row.projectId === ticket.projectId);
  const starts = own.map((row) => row.startDate ?? row.dueDate).filter((d): d is string => d !== null);
  const ends = own.map((row) => row.dueDate ?? row.startDate).filter((d): d is string => d !== null);
  const projects = gantt.projects.map((project) =>
    project.id === ticket.projectId
      ? { ...project, start: starts.length ? starts.reduce((a, b) => (b < a ? b : a)) : null, end: ends.length ? ends.reduce((a, b) => (b > a ? b : a)) : null }
      : project,
  );
  return { ...gantt, rows, projects };
}

/** The query of a node's Gantt: a project's tickets, or those of the projects under a program or a portfolio. */
export function ganttQueryOf(node: { readonly type: string; readonly key: string }): string {
  const key = JSON.stringify(node.key);
  const projects = node.type === 'project' ? `project = ${key}` : `project IN descendantsOf(${key})`;
  return `${projects} ORDER BY start`;
}

/** The scale of the address, the week by default. */
export function scaleOf(raw: string | undefined): GanttScale {
  return GANTT_SCALES.find((scale) => scale === raw) ?? 'week';
}

/** Where the last query of the Gantt is kept, in this browser. */
export const LAST_QUERY_KEY = 'mlbpp.gantt.query';

/** The last query run in this browser, if any. */
export function lastQuery(): string | null {
  try {
    return localStorage.getItem(LAST_QUERY_KEY) || null;
  } catch {
    return null;
  }
}

/** Keeps `query` as the last one run. */
export function rememberQuery(query: string): void {
  try {
    localStorage.setItem(LAST_QUERY_KEY, query);
  } catch {
    // Storage unavailable: nothing kept.
  }
}

/**
 * The day the timeline opens on: today when it falls within the rows'
 * dates, else the first dated day; none without dates.
 */
export function openingDay(rows: readonly GanttRow[], today: number): number | null {
  let first: number | null = null;
  let last: number | null = null;
  for (const row of rows) {
    const start = row.start ?? row.end;
    const end = row.end ?? row.start;
    if (start !== null && (first === null || start < first)) first = start;
    if (end !== null && (last === null || end > last)) last = end;
  }
  if (first === null || last === null) return null;
  return today >= first && today <= last ? today : first;
}
