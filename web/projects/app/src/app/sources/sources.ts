import { ExternalSource, ExternalSourceFrequency, ExternalSourceKind, isApiProblem } from 'ui';

export const SOURCE_KINDS: readonly ExternalSourceKind[] = ['json', 'csv'];
export const SOURCE_FREQUENCIES: readonly ExternalSourceFrequency[] = ['hourly', 'daily', 'weekly'];

/** How often the sources are read again while the worker reads one. */
export const SOURCES_POLL_MS = 3_000;

/** The largest CSV file the API takes. */
export const CSV_MAX_BYTES = 1024 * 1024;

const REASONS: ReadonlySet<string> = new Set([
  'unauthorized',
  'not_found',
  'address_refused',
  'busy',
  'unavailable',
  'unexpected_answer',
  'secret_unreadable',
  'not_a_list',
  'no_key',
  'no_label',
  'empty',
  'too_many',
  'too_many_kept',
  'too_long',
  'required',
]);

/** Translation key of why a source could not be read. */
export function sourceReasonKey(code: string): string {
  return `sources.reason.${REASONS.has(code) ? code : 'unknown'}`;
}

/** Translation key of what is wrong with what the source gives; null: the error is another. */
export function readingErrorKey(error: unknown): string | null {
  if (!isApiProblem(error)) return null;
  const field = error.code === 'external_source.unreadable' ? 'url' : 'content';
  const found = error.fieldErrors.find((e) => e.field === field);
  return found ? sourceReasonKey(found.code) : null;
}

/** Nothing was ever read from it. */
export function isWaiting(source: ExternalSource): boolean {
  return !source.pending && !source.failure && source.syncedAt === null;
}

/**
 * The text of a CSV file: UTF-8, or else the encoding spreadsheets still
 * give on Windows.
 */
export async function csvText(file: Blob): Promise<string> {
  const bytes = await file.arrayBuffer();
  try {
    return new TextDecoder('utf-8', { fatal: true }).decode(bytes);
  } catch {
    return new TextDecoder('windows-1252').decode(bytes);
  }
}
