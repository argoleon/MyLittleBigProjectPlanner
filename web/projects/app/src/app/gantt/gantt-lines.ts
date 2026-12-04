import { GANTT_SCALES, Gantt, GanttLink, GanttRow, GanttScale, GanttTicket, IssuePerson, IssueStatusRef, IssueTypeRef, dayOf } from 'ui';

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
}

/** The Gantt's lines, the timeline's rows (one each) and the dependencies between them. */
export interface GanttChart {
  readonly lines: readonly GanttLine[];
  readonly rows: readonly GanttRow[];
  readonly links: readonly GanttLink[];
}

const day = (iso: string | null) => (iso ? dayOf(iso) : null);

/**
 * The chart of `gantt`: each project's summary, then its tickets (a
 * milestone on its one day), and the dependencies between rows shown.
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
      });
      if (kind === 'milestone') {
        // One day: either of its dates.
        const on = day(ticket.dueDate ?? ticket.startDate);
        rows.push({ kind, start: on, end: on });
      } else {
        rows.push({ kind, start: day(ticket.startDate), end: day(ticket.dueDate), progress: ticket.progress / 100 });
      }
    }
  }
  const links: GanttLink[] = [];
  for (const dependency of gantt.dependencies) {
    const from = index.get(dependency.predecessorId);
    const to = index.get(dependency.successorId);
    if (from !== undefined && to !== undefined) links.push({ from, to });
  }
  return { lines, rows, links };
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
