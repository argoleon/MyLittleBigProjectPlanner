import { Workflow, WorkflowPlacement, WorkflowStatus, WorkflowTransition } from 'ui';

/** A change of a workflow made here: what it was, and what it became. */
export interface WorkflowChange {
  readonly before: Workflow;
  readonly after: Workflow;
}

/** What brings a workflow back to what it was before a change, in this order. */
export type UndoStep =
  | { readonly kind: 'removeTransition'; readonly id: string }
  | { readonly kind: 'saveStatus'; readonly status: WorkflowStatus }
  | { readonly kind: 'removeStatus'; readonly id: string }
  | { readonly kind: 'saveTransition'; readonly transition: WorkflowTransition }
  | { readonly kind: 'layout'; readonly placements: WorkflowPlacement[] };

/** What a status is, without its version nor its place. */
function statusContent(s: WorkflowStatus): string {
  return JSON.stringify([s.labelTranslations, s.portalLabelTranslations, s.category, s.isInitial]);
}

function transitionContent(t: WorkflowTransition): string {
  return JSON.stringify([t.nameTranslations, t.fromId, t.toId, t.rules]);
}

function place(s: WorkflowStatus | undefined): string {
  return s?.layout ? `${s.layout.x},${s.layout.y}` : '';
}

/** The places of `statuses`, as the API takes them; those computed are left out. */
function placements(statuses: readonly WorkflowStatus[]): WorkflowPlacement[] {
  return statuses.flatMap((s) => (s.layout ? [{ statusId: s.id, x: s.layout.x, y: s.layout.y }] : []));
}

function byId<T extends { readonly id: string }>(items: readonly T[]): Map<string, T> {
  return new Map(items.map((item) => [item.id, item]));
}

/**
 * The steps that undo `change` on `current`, the workflow as it is now. Only
 * what the change touched is put back: what someone else did since stays.
 * Null if they changed the same thing, or if the change removed something: a
 * status brought back would not be the same one for the tickets in it.
 */
export function undoSteps({ before, after }: WorkflowChange, current: Workflow): UndoStep[] | null {
  const was = { statuses: byId(before.statuses), transitions: byId(before.transitions) };
  const became = { statuses: byId(after.statuses), transitions: byId(after.transitions) };
  const now = { statuses: byId(current.statuses), transitions: byId(current.transitions) };
  const removed =
    before.statuses.some((s) => !became.statuses.has(s.id)) || before.transitions.some((t) => !became.transitions.has(t.id));
  if (removed) return null;

  const addedStatuses = after.statuses.filter((s) => !was.statuses.has(s.id));
  const addedTransitions = after.transitions.filter((t) => !was.transitions.has(t.id));
  const changedStatuses = before.statuses.filter((s) => statusContent(s) !== statusContent(became.statuses.get(s.id)!));
  const changedTransitions = before.transitions.filter(
    (t) => transitionContent(t) !== transitionContent(became.transitions.get(t.id)!),
  );
  const moved = before.statuses.some((s) => place(s) !== place(became.statuses.get(s.id)));

  const sameStatus = ({ id }: WorkflowStatus) => {
    const found = now.statuses.get(id);
    return !!found && statusContent(found) === statusContent(became.statuses.get(id)!);
  };
  const sameTransition = ({ id }: WorkflowTransition) => {
    const found = now.transitions.get(id);
    return !!found && transitionContent(found) === transitionContent(became.transitions.get(id)!);
  };
  // Removing a status takes its transitions with it: none someone else added.
  const onlyOwnTransitions = ({ id }: WorkflowStatus) =>
    current.transitions.every((t) => (t.fromId !== id && t.toId !== id) || became.transitions.has(t.id));
  const asLeft =
    [...addedStatuses, ...changedStatuses].every(sameStatus) &&
    [...addedTransitions, ...changedTransitions].every(sameTransition) &&
    addedStatuses.every(onlyOwnTransitions) &&
    (!moved || after.statuses.every((s) => place(s) === place(now.statuses.get(s.id))));
  if (!asLeft) return null;

  const steps: UndoStep[] = [
    ...addedTransitions.map(({ id }): UndoStep => ({ kind: 'removeTransition', id })),
    // The former initial status first: it takes the place of the one removed next.
    ...changedStatuses.map((status): UndoStep => ({ kind: 'saveStatus', status })),
    ...addedStatuses.map(({ id }): UndoStep => ({ kind: 'removeStatus', id })),
    ...changedTransitions.map((transition): UndoStep => ({ kind: 'saveTransition', transition })),
  ];
  if (moved) {
    const others = current.statuses.filter((s) => !became.statuses.has(s.id));
    steps.push({ kind: 'layout', placements: [...placements(before.statuses), ...placements(others)] });
  }
  return steps;
}
