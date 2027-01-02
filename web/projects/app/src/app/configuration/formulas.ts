import { ConfigField, FieldKind, FormulaProblem, Suggestion, Suggestions, fieldErrorTranslationKey } from 'ui';

/** Longest formula, in characters. */
export const FORMULA_MAX = 1000;

/** The types of field a formula can give. */
const CALCULABLE: readonly FieldKind[] = ['number', 'short_text', 'date', 'checkbox'];

export function canCalculate(kind: FieldKind): boolean {
  return CALCULABLE.includes(kind);
}

/** Whether `field` is calculated: never entered, required nor set by a rule. */
export function isCalculated(field: Pick<ConfigField, 'options'>): boolean {
  return field.options.formula != null;
}

/** What every ticket has, as formulas name it, with the translation key of its label. */
const SYSTEM_NAMES = ['summary', 'priority', 'start', 'due'] as const;

/** The functions of the language, with what they take, as the backend knows them (`domain::formula`). */
export const FUNCTIONS: readonly string[] = [
  'if',
  'isEmpty',
  'ifEmpty',
  'min',
  'max',
  'round',
  'floor',
  'ceil',
  'abs',
  'date',
  'year',
  'month',
  'day',
  'weekday',
  'length',
  'upper',
  'lower',
  'left',
  'contains',
];

const KEYWORDS = ['and', 'or', 'not', 'true', 'false', 'empty'] as const;

/** Most suggestions offered at once. */
const MAX_SUGGESTIONS = 12;

/** Whether `caret` is inside a quoted text of `formula`. */
function inText(formula: string, caret: number): boolean {
  let quote = '';
  for (let i = 0; i < caret; i++) {
    const c = formula.charAt(i);
    if (quote && c === '\\') i++;
    else if (quote) quote = c === quote ? '' : quote;
    else if (c === '"' || c === "'") quote = c;
  }
  return quote !== '';
}

/** What the words of a formula read as. */
export interface FormulaWords {
  /** The label of a field, in the member's language. */
  readonly label: (field: ConfigField) => string;
  readonly t: (key: string) => string;
}

/**
 * What may replace the word under the cursor: the fields a formula reads
 * (by identifier or label), then the functions and the words of the
 * language. Nothing inside a quoted text or a number.
 */
export function suggestFormula(formula: string, caret: number, fields: readonly ConfigField[], words: FormulaWords): Suggestions {
  const from = caret - (/\w*$/.exec(formula.slice(0, caret))?.[0].length ?? 0);
  const to = caret + (/^\w*/.exec(formula.slice(caret))?.[0].length ?? 0);
  const typed = formula.slice(from, caret).toLowerCase();
  if (inText(formula, caret) || /^\d/.test(typed)) return { from, to, suggestions: [] };
  const starts = (text: string) => text.toLowerCase().startsWith(typed);
  const named = (text: string, label: string | null, kind: Suggestion['kind'], detail: string | null = null): Suggestion => ({
    text,
    label,
    kind,
    detail,
  });
  const suggestions = [
    ...SYSTEM_NAMES.map((name) => named(name, words.t(`search.fields.${name}`), 'field')),
    ...fields.map((field) => named(field.key, words.label(field), 'field', field.kind)),
  ].filter((s) => starts(s.text) || (typed !== '' && (s.label ?? '').toLowerCase().includes(typed)));
  // A parenthesis already there is kept.
  const open = formula.charAt(to) === '(';
  for (const name of FUNCTIONS.filter(starts)) {
    const text = open ? name : `${name}()`;
    suggestions.push({ ...named(text, words.t(`config.fields.formula.functions.${name}`), 'function'), caret: name.length + 1 });
  }
  if (typed) suggestions.push(...KEYWORDS.filter(starts).map((word) => named(word, words.t(`config.fields.formula.words.${word}`), 'keyword')));
  return { from, to, suggestions: suggestions.slice(0, MAX_SUGGESTIONS) };
}

/** Why a formula is refused, and the part of it concerned. */
export interface FormulaMessage {
  readonly key: string;
  /** The position people count, from 1. */
  readonly position: number;
  readonly start: number;
  readonly end: number;
}

/** The message of `problem`: the API counts characters, a text field UTF-16 units. */
export function formulaMessage(formula: string, problem: FormulaProblem): FormulaMessage {
  const characters = [...formula];
  const units = (count: number) => characters.slice(0, count).join('').length;
  return {
    key: fieldErrorTranslationKey(problem.code),
    position: problem.position + 1,
    start: units(problem.position),
    end: units(problem.position + problem.length),
  };
}
