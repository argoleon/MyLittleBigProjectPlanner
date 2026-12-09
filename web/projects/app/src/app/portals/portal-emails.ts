import { PortalEmailFormat, PortalEmailTemplate, PortalEmailTemplateBody } from 'ui';
import type { RichTextDoc } from 'ui/rich-text';

/** The languages every template is written in. */
export const EMAIL_LANGUAGES = ['fr', 'en'] as const;
export type EmailLanguage = (typeof EMAIL_LANGUAGES)[number];

/** Longest subject and body, as the API checks them. */
export const SUBJECT_MAX = 200;
export const BODY_MAX = 10_000;

/** What the Emails tab edits of one template. */
export interface EmailDraft {
  readonly format: PortalEmailFormat;
  readonly subject: Readonly<Record<EmailLanguage, string>>;
  /** Plain text bodies, for `text`. */
  readonly text: Readonly<Record<EmailLanguage, string>>;
  /** Rich text bodies, for `rich`. */
  readonly rich: Readonly<Record<EmailLanguage, RichTextDoc | null>>;
}

/**
 * A plain text body as rich text: a paragraph per block of lines (blank
 * lines part them), a line break per line.
 */
export function textToDoc(text: string): RichTextDoc | null {
  const paragraphs = text
    .replace(/\r\n/g, '\n')
    .split(/\n\s*\n/)
    .map((p) => p.trim())
    .filter((p) => p.length > 0);
  if (paragraphs.length === 0) return null;
  return {
    type: 'doc',
    content: paragraphs.map((paragraph) => ({
      type: 'paragraph',
      content: paragraph.split('\n').flatMap((line, i) => {
        const text = line.length > 0 ? [{ type: 'text', text: line }] : [];
        return i === 0 ? text : [{ type: 'hardBreak' }, ...text];
      }),
    })),
  };
}

/** The text of a node and its children: line breaks kept, marks dropped. */
function inlineText(node: RichTextDoc): string {
  if (node.type === 'text') return node.text ?? '';
  if (node.type === 'hardBreak') return '\n';
  return (node.content ?? []).map(inlineText).join('');
}

/** The blocks of a document as paragraphs of text (lists item by item). */
function blockTexts(node: RichTextDoc): string[] {
  switch (node.type) {
    case 'doc':
    case 'bulletList':
    case 'orderedList':
    case 'listItem':
    case 'blockquote':
      return (node.content ?? []).flatMap(blockTexts);
    case 'horizontalRule':
      return [];
    default:
      return [inlineText(node)];
  }
}

/** A rich text body as plain text: blank lines between its blocks. */
export function docToText(doc: RichTextDoc | null): string {
  if (!doc) return '';
  return blockTexts(doc)
    .map((p) => p.trim())
    .filter((p) => p.length > 0)
    .join('\n\n');
}

function byLanguage<T>(of: (language: EmailLanguage) => T): Record<EmailLanguage, T> {
  return { fr: of('fr'), en: of('en') };
}

/** The draft of a template as the API reads it. */
export function draftOf(template: PortalEmailTemplate): EmailDraft {
  const bodies = template.bodyTranslations as Record<string, unknown>;
  const subject = byLanguage((l) => template.subjectTranslations[l] ?? '');
  if (template.format === 'rich') {
    const rich = byLanguage((l) => (bodies[l] as RichTextDoc | undefined) ?? null);
    return { format: 'rich', subject, rich, text: byLanguage((l) => docToText(rich[l])) };
  }
  const text = byLanguage((l) => (typeof bodies[l] === 'string' ? (bodies[l] as string) : ''));
  return { format: 'text', subject, text, rich: byLanguage((l) => textToDoc(text[l])) };
}

/** The body the API takes for `draft`, in its format. */
export function bodyOf(draft: EmailDraft): PortalEmailTemplateBody {
  return {
    format: draft.format,
    subjectTranslations: { ...draft.subject },
    bodyTranslations: draft.format === 'text' ? { ...draft.text } : { ...draft.rich },
  };
}

/** `{{name}}`, as a template writes a variable. */
export function placeholder(name: string): string {
  return `{{${name}}}`;
}
