// Tests of icons.mjs: which icons the code uses, and what `just
// icons-check` reports. Run with `node --test` (`just icons-check`).
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { FALLBACK, collect, fromTemplate, fromTypeScript, namesModule, problems, symbolNames } from './icons.mjs';

test('a template uses the text of its icons, the literals of their bindings and icon attributes', () => {
  const html = `
    <mat-icon aria-hidden="true">home</mat-icon>
    <mat-icon class="x">{{ open() ? 'expand_less' : "expand_more" }}</mat-icon>
    <mat-icon>{{ item.icon }}</mat-icon>
    <ui-empty-state icon="inbox" title="Nothing" />
    <ui-type-chip [iconName]="'flag'" [label]="'not_an_icon_here'" />
    <ui-thing [icon]="home" />
    <p title="search">text</p>`;
  assert.deepEqual(fromTemplate(html).sort(), ['expand_less', 'expand_more', 'flag', 'home', 'inbox']);
});

// Raw literals: collect() keeps those that are Material Symbols ('pdf' is not).
test('TypeScript uses the literals named after an icon, and its inline templates', () => {
  const source = `
    const TYPE_ICONS = ['bolt', 'bookmark'];
    const NAV = [{ route: '/home', icon: 'home', label: 'nav.home' }];
    class C {
      readonly icons: Record<string, string> = { a: 'add', b: 'delete' };
      protected iconOf(kind: string): string { return kind === 'pdf' ? 'picture_as_pdf' : 'description'; }
      private readonly brandIcon = computed(() => (this.dark() ? 'dark_mode' : 'light_mode'));
      update() { this.icon.set('check'); this.state.icon = 'sync'; this.title = 'search'; }
    }
    @Component({ template: \`<mat-icon>close</mat-icon>\` })
    class D {}
    const other = 'settings';`;
  assert.deepEqual(fromTypeScript(source).sort(), [
    'add', 'bolt', 'bookmark', 'check', 'close', 'dark_mode', 'delete', 'description', 'home', 'light_mode', 'pdf', 'picture_as_pdf', 'sync',
  ]);
});

test('the names are the Material Symbols of the package', () => {
  const symbols = symbolNames('type MaterialSymbols = [\n  "123",\n  "home",\n  "help"\n];');
  assert.deepEqual([...symbols], ['123', 'home', 'help']);
});

test('the code of the applications uses known icons, the fallback among them', () => {
  const used = collect();
  const symbols = symbolNames();
  assert.ok(used.includes(FALLBACK));
  assert.ok(used.includes('home') && used.includes('bug_report'), 'the navigation and the default types');
  assert.ok(used.every((name) => symbols.has(name)));
  assert.ok(used.length > 50 && used.length < 600, `${used.length} icons`);
});

test('the check reports what is missing, unused or out of date', () => {
  const record = { names: ['help', 'home'], sha256: 'abc' };
  const fine = { used: ['help', 'home'], record, fontSha256: 'abc', namesTs: namesModule(record.names) };
  assert.deepEqual(problems(fine), []);
  assert.match(problems({ ...fine, used: ['help', 'home', 'star'] }).join('\n'), /missing from the font: star/);
  assert.match(problems({ ...fine, used: ['help'] }).join('\n'), /no longer uses: home/);
  assert.match(problems({ ...fine, fontSha256: 'def' }).join('\n'), /is not the font/);
  assert.match(problems({ ...fine, namesTs: '' }).join('\n'), /does not list the font's icons/);
});
