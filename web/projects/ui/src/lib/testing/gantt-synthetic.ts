/**
 * Synthetic Gantt data (L12-US01): the benchmark's 5,000 rows and 2,000
 * dependencies, and the specs' smaller sets. Deterministic: one seed, one
 * dataset, so that measures compare from run to run.
 */
import { GanttLink, GanttRow } from '../gantt/gantt-geometry';
import { Day, dayOf } from '../gantt/gantt-time';

export interface SyntheticGantt {
  readonly rows: readonly GanttRow[];
  readonly links: readonly GanttLink[];
  readonly today: Day;
  /** The number of project summaries among the rows. */
  readonly groups: number;
}

export interface SyntheticOptions {
  /** Rows, summaries included (5,000 by default). */
  readonly rows?: number;
  /** Dependencies (2,000 by default). */
  readonly links?: number;
  /** Rows per project, its summary included (50 by default). */
  readonly groupSize?: number;
  readonly seed?: number;
  /** The first day of the plan. */
  readonly start?: string;
}

/** A small, fast pseudo-random generator (mulberry32): numbers in [0, 1). */
export function seededRandom(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4_294_967_296;
  };
}

/**
 * Projects of `groupSize` rows (a summary spanning its tickets, then
 * tickets of 1 to 30 days over about ten months, 4 % milestones), and
 * dependencies mostly between close tickets of a project, one in ten
 * across projects; those whose successor starts too early are violated.
 */
export function syntheticGantt(options: SyntheticOptions = {}): SyntheticGantt {
  const count = options.rows ?? 5_000;
  const wanted = options.links ?? 2_000;
  const groupSize = Math.max(2, options.groupSize ?? 50);
  const random = seededRandom(options.seed ?? 42);
  const first = dayOf(options.start ?? '2026-01-05');
  const pick = (max: number) => Math.floor(random() * max);

  const rows: GanttRow[] = [];
  const tasks: number[] = [];
  let groups = 0;
  for (let index = 0; index < count; index++) {
    if (index % groupSize === 0) {
      rows.push({ kind: 'group', start: null, end: null });
      groups++;
      continue;
    }
    const group = Math.floor(index / groupSize);
    const start = first + (group % 12) * 20 + pick(300);
    if (random() < 0.04) {
      rows.push({ kind: 'milestone', start, end: start });
    } else {
      rows.push({
        kind: 'task',
        start,
        end: start + pick(30),
        progress: Math.round(random() * 10) / 10,
      });
    }
    tasks.push(index);
  }
  // Each summary spans its tickets.
  for (let group = 0; group * groupSize < count; group++) {
    const head = group * groupSize;
    let start = Infinity;
    let end = -Infinity;
    for (let index = head + 1; index < Math.min(count, head + groupSize); index++) {
      start = Math.min(start, rows[index].start ?? Infinity);
      end = Math.max(end, rows[index].end ?? -Infinity);
    }
    if (Number.isFinite(start)) rows[head] = { kind: 'group', start, end };
  }

  const links: GanttLink[] = [];
  const seen = new Set<string>();
  for (
    let attempt = 0;
    links.length < wanted && attempt < wanted * 20 && tasks.length > 1;
    attempt++
  ) {
    const from = tasks[pick(tasks.length)];
    const to = random() < 0.1 ? tasks[pick(tasks.length)] : from + 1 + pick(10);
    if (to === from || to >= count || rows[to].kind === 'group' || seen.has(`${from}>${to}`))
      continue;
    seen.add(`${from}>${to}`);
    const end = rows[from].end ?? 0;
    const start = rows[to].start ?? 0;
    links.push({ from, to, violated: start <= end });
  }
  return { rows, links, today: first + 120, groups };
}
