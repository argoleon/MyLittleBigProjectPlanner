import { Burndown, Sprint } from 'ui';

/** Where the last known day of a burndown stands against the ideal line. */
export interface BurndownSummary {
  /** The last day known, `YYYY-MM-DD`; `null` before the first day ends. */
  readonly date: string | null;
  readonly remaining: number;
  /** How far from the ideal line: above (behind), below (ahead), or on it. */
  readonly position: 'above' | 'below' | 'on';
  readonly gap: number;
}

/** What a burndown says at its last known day. */
export function burndownSummary(burndown: Burndown): BurndownSummary {
  const known = burndown.days.filter((day) => day.remaining !== null && day.remaining !== undefined);
  const last = known[known.length - 1];
  if (!last) return { date: null, remaining: burndown.start, position: 'on', gap: 0 };
  const remaining = last.remaining ?? 0;
  const gap = Math.round((remaining - last.ideal) * 100) / 100;
  return { date: last.date, remaining, position: gap > 0 ? 'above' : gap < 0 ? 'below' : 'on', gap: Math.abs(gap) };
}

/** The sprint a board's reports open on: the active one, else the last closed. */
export function defaultSprint(sprints: readonly Sprint[]): Sprint | null {
  return sprints.find((s) => s.state === 'active') ?? sprints.find((s) => s.state === 'closed') ?? null;
}
