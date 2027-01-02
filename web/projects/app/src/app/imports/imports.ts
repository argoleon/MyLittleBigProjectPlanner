import { Import, ImportFinding, ImportState, ImportSystem, errorTranslationKey, isApiProblem } from 'ui';

/** The tools projects are imported from: proper names, never translated. */
const SYSTEM_NAMES: Readonly<Record<ImportSystem, string>> = { jira: 'Jira', openproject: 'OpenProject' };
export const IMPORT_SYSTEMS = Object.keys(SYSTEM_NAMES) as readonly ImportSystem[];

/** The name of the tool `system`, as stored if it is another one. */
export function systemName(system: string): string {
  return (SYSTEM_NAMES as Readonly<Record<string, string>>)[system] ?? system;
}

/** How often an import is read again while the worker has it. */
export const IMPORT_POLL_MS = 3_000;

/** Projects one import reads at most (the API's limit). */
export const IMPORT_PROJECTS_MAX = 20;

/** The steps of the assistant, in order. */
export const IMPORT_STEPS = ['source', 'projects', 'mapping', 'check', 'import'] as const;
export type ImportStep = (typeof IMPORT_STEPS)[number];

const STEP_OF: Readonly<Record<ImportState, ImportStep>> = {
  reading: 'projects',
  mapping: 'mapping',
  checking: 'check',
  checked: 'check',
  writing: 'import',
  completed: 'import',
};

/** The step an import is at. */
export function stepOf(state: ImportState): ImportStep {
  return STEP_OF[state];
}

/** The worker has it: it moves by itself. */
export function isRunning(item: Pick<Import, 'state' | 'failure'>): boolean {
  return item.failure === null && (item.state === 'reading' || item.state === 'checking' || item.state === 'writing');
}

/** It can be given up: not over, and nothing is being created right now. */
export function canGiveUp(item: Pick<Import, 'state' | 'failure'>): boolean {
  return item.state !== 'completed' && (item.state !== 'writing' || item.failure !== null);
}

const REASONS: ReadonlySet<string> = new Set([
  'unauthorized',
  'not_found',
  'address_refused',
  'busy',
  'unavailable',
  'unexpected_answer',
  'connection_missing',
  'connection_changed',
  'secret_unreadable',
  'config_missing',
  'config_draft',
  'mapping_outdated',
  'projects_outdated',
  'requester_missing',
  'storage_missing',
  'interrupted',
]);

/** Translation key of why a source did not answer, or an import stopped. */
export function reasonKey(code: string): string {
  return `imports.reason.${REASONS.has(code) ? code : 'unknown'}`;
}

/** Translation key of why an import could not be run again. */
export function againErrorKey(error: unknown): string {
  if (!isApiProblem(error)) return errorTranslationKey('unknown');
  return error.code === 'import.source_unreachable' ? 'imports.again.noConnection' : error.translationKey;
}

/** What keeps a ticket from being created or updated; anything else only loses a part of it. */
const REFUSALS: ReadonlySet<string> = new Set(['unmapped', 'subtask_without_parent', 'already_imported', 'moved_here', 'type_kept']);

const LOSSES: ReadonlySet<string> = new Set([
  ...REFUSALS,
  'parent_missing',
  'parent_not_allowed',
  'field_ignored',
  'field_not_applicable',
  'value_unknown',
  'value_invalid',
  'person_unknown',
  'date_dropped',
  'summary_cut',
  'text_simplified',
  'link_kind_changed',
  'link_outside',
  'link_cycle',
  'author_unknown',
  'comment_simplified',
  'restriction_lost',
  'time_split',
  'time_comment_cut',
  'file_too_large',
  'file_over_quota',
  'file_unavailable',
  'number_taken',
]);

export function isRefusal(finding: Pick<ImportFinding, 'loss'>): boolean {
  return REFUSALS.has(finding.loss);
}

/** Translation key of what tickets lost. */
export function lossKey(loss: string): string {
  return `imports.loss.${LOSSES.has(loss) ? loss : 'unknown'}`;
}
