import { IssueTypeRef, StatusCategory, WorkItemKind } from 'ui';

// Shared with the request portal: see `ui/src/lib/forms/custom-fields.ts`.
export { apiValue, controlOf, emptyOf, isEmpty, isIssueKey, rawOf } from 'ui';
export type { FieldRaw } from 'ui';

/**
 * The types offered at creation: under a parent, those it may hold;
 * otherwise those that are no sub-task.
 */
export function typesFor(types: readonly IssueTypeRef[], parentTypeId: string | null): IssueTypeRef[] {
  return parentTypeId === null ? types.filter((t) => !t.isSubtask) : types.filter((t) => t.parentIds.includes(parentTypeId));
}

/** The chip category of a status category of the API. */
export function chipCategory(category: string): StatusCategory {
  return category === 'in_progress' ? 'progress' : category === 'done' ? 'done' : 'todo';
}

/** The chip kind of a type color. */
export function chipKind(color: string): WorkItemKind {
  return (['story', 'bug', 'task', 'epic'] as const).find((kind) => kind === color) ?? 'task';
}
