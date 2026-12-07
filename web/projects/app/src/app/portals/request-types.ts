import { moveItemInArray } from '@angular/cdk/drag-drop';
import { FieldKind, RequestField, RequestFieldBuiltin, RequestFieldFields, RequestFieldOffer, RequestTypeOption } from 'ui';

/** Longest name of a request type, per language. */
export const NAME_MAX = 80;
/** Longest description of a request type, per language. */
export const DESCRIPTION_MAX = 300;
/** Longest label of a field on a form, per language. */
export const FIELD_LABEL_MAX = 80;
/** Longest help text of a field on a form, per language. */
export const HELP_MAX = 200;
/** Longest public label of a status, per language. */
export const STATUS_LABEL_MAX = 60;
/** Most fields on a form. */
export const MAX_FIELDS = 30;

/** Material Symbols offered as request type icons. */
export const ICONS = [
  'report',
  'bug_report',
  'help',
  'key',
  'devices',
  'support_agent',
  'build',
  'lock_reset',
  'person_add',
  'shopping_cart',
  'description',
  'event',
  'school',
  'campaign',
  'lightbulb',
  'chat',
] as const;

/** A field of a form, built-in or of the configuration. */
export interface FieldRefLike {
  readonly builtin?: RequestFieldBuiltin | null;
  readonly fieldId?: string | null;
}

/** A stable key of a field reference: `builtin:summary`, `field:<id>`. */
export function refKey(field: FieldRefLike): string {
  return field.builtin ? `builtin:${field.builtin}` : `field:${field.fieldId ?? ''}`;
}

/** A row of the form editor: what a field is, and how the admin set it. */
export interface FieldRowValue {
  readonly key: string;
  readonly builtin: RequestFieldBuiltin | null;
  readonly fieldId: string | null;
  /** The field's own label. */
  readonly label: string;
  readonly kind: FieldKind | null;
  /** Required by the configuration (the summary always is): stays, required. */
  readonly locked: boolean;
  readonly required: boolean;
  readonly labelTranslations: Readonly<Record<string, string>>;
  readonly helpTranslations: Readonly<Record<string, string>>;
}

/** A field as a request type sets it. */
export interface SetField extends FieldRefLike {
  readonly required?: boolean;
  readonly labelTranslations?: Readonly<Record<string, string>>;
  readonly helpTranslations?: Readonly<Record<string, string>>;
}

function rowOf(offer: RequestFieldOffer, set?: SetField): FieldRowValue {
  return {
    key: refKey(offer),
    builtin: offer.builtin ?? null,
    fieldId: offer.fieldId ?? null,
    label: offer.label ?? '',
    kind: offer.kind ?? null,
    locked: offer.requiredByConfiguration,
    required: offer.requiredByConfiguration || (set?.required ?? false),
    labelTranslations: set?.labelTranslations ?? {},
    helpTranslations: set?.helpTranslations ?? {},
  };
}

/**
 * The rows of a form for an issue type offering `option`'s fields: the
 * fields `set` lists that it still offers, in their order; then those the
 * configuration requires that `set` lacks. A new form (no `set`) starts
 * with the summary, the required fields and the description.
 */
export function rowsFor(option: RequestTypeOption, set?: readonly SetField[]): FieldRowValue[] {
  const offers = new Map(option.fields.map((offer) => [refKey(offer), offer]));
  const start: readonly SetField[] = set ?? option.fields.filter((o) => o.requiredByConfiguration || o.builtin === 'description');
  const rows: FieldRowValue[] = [];
  for (const field of start) {
    const offer = offers.get(refKey(field));
    if (offer && !rows.some((r) => r.key === refKey(field))) rows.push(rowOf(offer, field));
  }
  for (const offer of option.fields) {
    if (offer.requiredByConfiguration && !rows.some((r) => r.key === refKey(offer))) rows.push(rowOf(offer));
  }
  return rows;
}

/** The fields `option` offers that `rows` lack, in the configuration's order. */
export function addable(option: RequestTypeOption | null, rows: readonly FieldRowValue[]): RequestFieldOffer[] {
  if (!option) return [];
  const taken = new Set(rows.map((r) => r.key));
  return option.fields.filter((offer) => !taken.has(refKey(offer)));
}

/** A row for the offered field `offer`, optional. */
export function newRow(offer: RequestFieldOffer): FieldRowValue {
  return rowOf(offer);
}

/** What the API expects for the rows. */
export function fieldsBody(rows: readonly FieldRowValue[]): RequestFieldFields[] {
  return rows.map((row) => ({
    ...(row.builtin ? { builtin: row.builtin } : { fieldId: row.fieldId }),
    required: row.locked || row.required,
    labelTranslations: { ...row.labelTranslations },
    helpTranslations: { ...row.helpTranslations },
  }));
}

/** The ids of `items` once the one at `from` moved to `to`. */
export function reorderedIds(items: readonly { id: string }[], from: number, to: number): string[] {
  const ids = items.map((item) => item.id);
  moveItemInArray(ids, from, to);
  return ids;
}

/** The fields a request type's form shows (those still offered). */
export function shownCount(fields: readonly RequestField[]): number {
  return fields.filter((f) => !f.dropped).length;
}
