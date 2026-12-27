// The icons of the applications (#474): which Material Symbols the code
// uses, so that the self-hosted icon font holds those only.
//
// An icon is a Material Symbols name (node_modules/material-symbols/
// index.d.ts) found in the sources (`.ts` and `.html` under projects/*/src,
// tests and generated code aside):
//
// - the text of a `<mat-icon>`, or the string literals of its bindings
//   (`{{ open ? 'expand_less' : 'expand_more' }}`), in templates and inline
//   templates;
// - the value of an attribute named after an icon (`icon="inbox"`,
//   `[iconName]="'flag'"`);
// - in TypeScript, the string literals under a declaration, property,
//   assignment or call named after an icon (`icon: 'home'`,
//   `const TYPE_ICONS = [...]`, `iconOf() { return 'description' }`,
//   `this.icon.set('check')`).
//
// Names that come from the API (the icon of an issue type or a request
// type) are drawn when they are in the font, else as FALLBACK
// (`iconOrFallback` in projects/ui/src/lib/icons/).
//
// Usage (from web/, through `just icons` and `just icons-check`):
//   node scripts/icons.mjs --list        the names, one a line
//   node scripts/icons.mjs --write-ts    projects/ui/src/lib/icons/icon-names.ts from the font's record
//   node scripts/icons.mjs --check       fails if the font misses a name of the code, or does not match its record
import { createHash } from 'node:crypto';
import { readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import ts from 'typescript';

export const FALLBACK = 'help';
export const SOURCES = ['projects/app/src', 'projects/portal/src', 'projects/ui/src'];
const SKIP = [/\.spec\.ts$/, /\/generated\//, /\/testing\//, /\/icons\/icon-names\.ts$/];
export const FONT_DIR = 'projects/ui/styles/icons';
/** What `scripts/subset-icons.py` wrote: the names in the font and the font's SHA-256. */
export const RECORD = join(FONT_DIR, 'subset.json');
export const FONT = join(FONT_DIR, 'material-symbols-outlined.woff2');
export const NAMES_TS = 'projects/ui/src/lib/icons/icon-names.ts';

const ICONISH = /icon/i;

/** Every Material Symbols name, from the package's type declarations. */
export function symbolNames(declarations = readFileSync('node_modules/material-symbols/index.d.ts', 'utf8')) {
  return new Set([...declarations.matchAll(/^\s*"([a-z0-9_]+)",?$/gm)].map((m) => m[1]));
}

const literals = (text) => [...text.matchAll(/'([a-z0-9_]+)'|"([a-z0-9_]+)"/g)].map((m) => m[1] ?? m[2]);

/** The names an Angular template uses. */
export function fromTemplate(html) {
  const found = [];
  for (const [, content] of html.matchAll(/<mat-icon\b[^>]*>([\s\S]*?)<\/mat-icon>/g)) {
    const text = content.trim();
    if (/^[a-z0-9_]+$/.test(text)) found.push(text);
    for (const [, expression] of text.matchAll(/\{\{([\s\S]*?)\}\}/g)) found.push(...literals(expression));
  }
  for (const [, bound, name, value] of html.matchAll(/\s(\[?)([a-zA-Z.-]+)\]?\s*=\s*"([^"]*)"/g)) {
    if (!ICONISH.test(name)) continue;
    // A plain attribute holds the name; a bound one, an expression.
    if (bound) found.push(...literals(value));
    else if (/^[a-z0-9_]+$/.test(value)) found.push(value);
  }
  return found;
}

/** The names a TypeScript file uses, its inline templates included. */
export function fromTypeScript(source, fileName = 'source.ts') {
  const file = ts.createSourceFile(fileName, source, ts.ScriptTarget.Latest, true);
  const found = [];
  const named = (node) => {
    const name = node.name ?? node.expression ?? node.left;
    return name !== undefined && ICONISH.test(name.getText(file));
  };
  const underIcon = (node) => {
    for (let at = node.parent; at; at = at.parent) {
      switch (at.kind) {
        case ts.SyntaxKind.VariableDeclaration:
        case ts.SyntaxKind.PropertyAssignment:
        case ts.SyntaxKind.PropertyDeclaration:
        case ts.SyntaxKind.MethodDeclaration:
        case ts.SyntaxKind.FunctionDeclaration:
        case ts.SyntaxKind.GetAccessor:
        case ts.SyntaxKind.CallExpression:
          if (named(at)) return true;
          break;
        case ts.SyntaxKind.BinaryExpression:
          if (at.operatorToken.kind === ts.SyntaxKind.EqualsToken && named(at)) return true;
          break;
      }
    }
    return false;
  };
  const visit = (node) => {
    if (ts.isStringLiteralLike(node)) {
      const parent = node.parent;
      if (ts.isPropertyAssignment(parent) && parent.name.getText(file) === 'template') {
        found.push(...fromTemplate(node.text));
      } else if (underIcon(node)) {
        found.push(node.text);
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(file);
  return found;
}

function files(dir) {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return files(path);
    return /\.(ts|html)$/.test(name) && !SKIP.some((re) => re.test(path)) ? [path] : [];
  });
}

/** The Material Symbols names the sources under `roots` use, FALLBACK included, sorted. */
export function collect(roots = SOURCES, symbols = symbolNames()) {
  const used = new Set([FALLBACK]);
  for (const path of roots.flatMap(files)) {
    const text = readFileSync(path, 'utf8');
    const names = path.endsWith('.html') ? fromTemplate(text) : fromTypeScript(text, path);
    for (const name of names) if (symbols.has(name)) used.add(name);
  }
  return [...used].sort();
}

/** The TypeScript module of the font's names. */
export function namesModule(names) {
  return [
    '// Generated by `just icons` (scripts/icons.mjs): do not edit.',
    '/** The Material Symbols the self-hosted icon font holds. */',
    'export const ICON_NAMES: ReadonlySet<string> = new Set([',
    ...names.map((name) => `  '${name}',`),
    ']);',
    '',
  ].join('\n');
}

/** What is wrong between the code, the font and its record; nothing when they agree. */
export function problems({ used, record, fontSha256, namesTs }) {
  const found = [];
  const inFont = new Set(record.names);
  const missing = used.filter((name) => !inFont.has(name));
  if (missing.length) found.push(`icons used by the code but missing from the font: ${missing.join(', ')}`);
  const unused = record.names.filter((name) => !used.includes(name));
  if (unused.length) found.push(`icons in the font that the code no longer uses: ${unused.join(', ')}`);
  if (fontSha256 !== record.sha256) found.push(`${FONT} is not the font ${RECORD} records`);
  if (namesTs !== namesModule(record.names)) found.push(`${NAMES_TS} does not list the font's icons`);
  return found;
}

const sha256 = (path) => createHash('sha256').update(readFileSync(path)).digest('hex');

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const mode = process.argv[2];
  if (mode === '--list') {
    process.stdout.write(`${collect().join('\n')}\n`);
  } else if (mode === '--write-ts') {
    const record = JSON.parse(readFileSync(RECORD, 'utf8'));
    writeFileSync(NAMES_TS, namesModule(record.names));
  } else if (mode === '--check') {
    const record = JSON.parse(readFileSync(RECORD, 'utf8'));
    const found = problems({ used: collect(), record, fontSha256: sha256(FONT), namesTs: readFileSync(NAMES_TS, 'utf8') });
    for (const problem of found) console.error(problem);
    if (found.length) {
      console.error('Run `just icons` to subset the font again.');
      process.exit(1);
    }
    console.log(`Icon font OK: ${record.names.length} icons.`);
  } else {
    console.error('usage: node scripts/icons.mjs --list | --write-ts | --check');
    process.exit(2);
  }
}
